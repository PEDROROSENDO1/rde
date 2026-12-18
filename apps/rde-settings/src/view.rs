//! Views do aplicativo de Configurações.
//!
//! Toda a aparência vem do design system (`rde-ui`): `panel`, `subtle_card`,
//! `section_label`, `toggle_switch`, `level_slider_range`, `pressable`, etc.
//! As views são funções puras sobre `SettingsApp` e não fazem I/O.

use crate::app::{AppearanceTab, BluetoothCommand, Message, Section, SettingsApp};
use iced::widget::{Space, column, container, pick_list, row, scrollable, svg, text_input};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use rde_core::{ThemeMode, WallpaperFit, config_path, greeter_config_path, theme_path};
use rde_platform::{
    AudioDevice, BluetoothDevice, DefaultCandidate, DefaultRole, NetworkDevice, PowerAction,
    PowerProfile,
};
use rde_ui::icons;
use rde_ui::prelude::*;
use std::fmt;

pub(crate) fn view(app: &SettingsApp) -> Element<'_, Message> {
    let theme = &app.theme;
    let body = row![sidebar_view(theme, app.section), content(theme, app)]
        .width(Length::Fill)
        .height(Length::Fill);

    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(color_rgba(
                theme.tokens.surfaces.window_bg_rgba,
            ))),
            text_color: Some(theme.text_primary()),
            ..container::Style::default()
        })
        .into()
}

fn sidebar_view<'a>(theme: &'a RdeTheme, current: Section) -> Element<'a, Message> {
    let groups = Section::GROUPS
        .iter()
        .map(|(label, sections)| {
            let items = sections
                .iter()
                .map(|section| {
                    SidebarItem::new(
                        section_icon(*section),
                        section.label(),
                        *section == current,
                        Message::SelectSection(*section),
                    )
                })
                .collect();
            SidebarGroup::new(label, items)
        })
        .collect();

    let footer = column![
        text(theme, "RocketDesktop", 10.0, theme.text_muted()),
        text(
            theme,
            concat!("Configurações · v", env!("CARGO_PKG_VERSION")),
            10.0,
            theme.text_muted()
        ),
    ]
    .spacing(3)
    .into();

    sidebar(
        theme,
        SidebarProps {
            icon: icons::settings().clone(),
            title: "Configurações",
            subtitle: "RocketDesktop",
            groups,
            footer,
        },
    )
}

fn section_icon(section: Section) -> svg::Handle {
    match section {
        Section::Appearance => icons::sliders().clone(),
        Section::Wallpaper => icons::image().clone(),
        Section::Monitors => icons::monitor().clone(),
        Section::Audio => icons::volume_high().clone(),
        Section::Power => icons::power().clone(),
        Section::Network => icons::wifi().clone(),
        Section::Bluetooth => icons::bluetooth().clone(),
        Section::DefaultApps => icons::grid_apps().clone(),
        Section::Account => icons::user().clone(),
        Section::Greeter => icons::lock().clone(),
        Section::About => icons::rocket().clone(),
    }
}

fn content<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let header = column![
        strong(theme, app.section.label(), 22.0, theme.text_primary()),
        Space::new().height(4),
        text(theme, app.section.subtitle(), 12.5, theme.text_muted()),
    ]
    .width(Length::Fill);

    let body: Element<'a, Message> = match app.section {
        Section::Appearance => appearance(theme, app),
        Section::Wallpaper => wallpaper(theme, app),
        Section::Monitors => monitors(theme, app),
        Section::Audio => audio(theme, app),
        Section::Power => power(theme, app),
        Section::Network => network(theme, app),
        Section::Bluetooth => bluetooth(theme, app),
        Section::DefaultApps => default_apps(theme, app),
        Section::Account => account(theme, app),
        Section::Greeter => greeter(theme, app),
        Section::About => about(theme),
    };

    container(
        column![
            header,
            Space::new().height(18),
            scrollable(body).height(Length::Fill),
            Space::new().height(12),
            menu_divider(theme),
            Space::new().height(10),
            footer(theme, app.save_error.as_deref()),
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(Padding::from([24.0, 28.0]))
    .into()
}

fn appearance<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let mut tabs = row![].spacing(6).align_y(Alignment::Center);
    for tab in AppearanceTab::ALL {
        let active = app.appearance_tab == tab;
        tabs = tabs.push(text_button(
            theme,
            tab.label(),
            if active {
                ButtonTone::Primary
            } else {
                ButtonTone::Ghost
            },
            Some(Message::SelectAppearanceTab(tab)),
        ));
    }

    let body: Element<'a, Message> = match app.appearance_tab {
        AppearanceTab::Theme => appearance_theme(theme, app),
        AppearanceTab::Dock => dock(theme, app),
        AppearanceTab::TopBar => top_bar(theme, app),
    };

    column![tabs, Space::new().height(16), body,]
        .width(Length::Fill)
        .into()
}

fn appearance_theme<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    column![
        section_label(theme, "MODO DO TEMA"),
        Space::new().height(6),
        row![
            theme_option(
                theme,
                ThemeMode::Dark,
                app.config.theme_mode == ThemeMode::Dark
            ),
            theme_option(
                theme,
                ThemeMode::Light,
                app.config.theme_mode == ThemeMode::Light
            ),
        ]
        .spacing(10)
        .width(Length::Fill),
        Space::new().height(16),
        subtle_card(
            theme,
            row![
                icon_badge(theme, icons::sun().clone(), true, 32.0),
                Space::new().width(10),
                column![
                    strong(theme, "Tema em uso", 12.0, theme.text_primary()),
                    text(
                        theme,
                        app.theme.tokens.name.as_str(),
                        11.0,
                        theme.text_muted()
                    ),
                ]
                .spacing(2)
                .width(Length::Fill),
                text(theme, "theme.ron", 11.0, theme.text_muted()),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        ),
        Space::new().height(16),
        subtle_card(
            theme,
            column![
                strong(
                    theme,
                    "Aplicação em tempo real",
                    12.5,
                    theme.text_primary()
                ),
                Space::new().height(4),
                text(
                    theme,
                    "O shell observa config.ron e theme.ron e aplica as mudanças assim que elas são salvas. Se você personalizou theme.ron à mão, esse arquivo tem precedência sobre o modo escolhido aqui.",
                    11.5,
                    theme.text_muted()
                ),
            ]
            .width(Length::Fill),
        ),
    ]
    .width(Length::Fill)
    .into()
}

fn theme_option<'a>(theme: &'a RdeTheme, mode: ThemeMode, active: bool) -> Element<'a, Message> {
    let icon = match mode {
        ThemeMode::Dark => icons::moon().clone(),
        ThemeMode::Light => icons::sun().clone(),
    };
    let description = match mode {
        ThemeMode::Dark => "Grafite com destaque azul",
        ThemeMode::Light => "Superfícies claras de alto contraste",
    };

    let content = column![
        row![
            icon_badge(theme, icon, active, 34.0),
            Space::new().width(Length::Fill),
            if active {
                text(theme, "Ativo", 11.0, theme.accent())
            } else {
                text(theme, "Selecionar", 11.0, theme.text_muted())
            },
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
        Space::new().height(12),
        strong(theme, mode.label(), 14.5, theme.text_primary()),
        Space::new().height(2),
        text(theme, description, 11.5, theme.text_muted()),
    ]
    .width(Length::Fill);

    let card = container(content)
        .width(Length::FillPortion(1))
        .padding(Padding::from([14.0, 14.0]));

    pressable(
        card,
        Some(Message::SetThemeMode(mode)),
        move |hover, press| {
            let emphasis = hover * 0.05 + press * 0.04;
            container::Style {
                background: Some(Background::Color(if active {
                    alpha(theme.accent(), 0.10 + press * 0.05)
                } else {
                    alpha(theme.text_primary(), 0.03 + emphasis)
                })),
                text_color: Some(theme.text_primary()),
                border: Border {
                    color: if active {
                        alpha(theme.accent(), 0.55)
                    } else if hover > 0.5 {
                        theme.border_hover()
                    } else {
                        alpha(theme.text_primary(), 0.10)
                    },
                    width: 1.0,
                    radius: theme.radius_card().into(),
                },
                ..container::Style::default()
            }
        },
    )
}

#[derive(Clone, Debug, PartialEq)]
struct ResolutionChoice {
    width: i32,
    height: i32,
    label: String,
}

impl fmt::Display for ResolutionChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct RefreshChoice {
    width: i32,
    height: i32,
    refresh_mhz: i32,
    label: String,
}

impl fmt::Display for RefreshChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct DeviceChoice {
    name: String,
    label: String,
}

impl fmt::Display for DeviceChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

fn status_text<'a>(
    theme: &'a RdeTheme,
    status: Option<&'a (bool, String)>,
) -> Option<Element<'a, Message>> {
    status.map(|(ok, message)| {
        text(
            theme,
            message.as_str(),
            11.5,
            if *ok { theme.success() } else { theme.danger() },
        )
    })
}

fn wallpaper<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let source = app.config.wallpaper.source.as_deref();
    let current_title = app
        .config
        .wallpaper
        .original_name
        .as_deref()
        .unwrap_or("Nenhum papel de parede personalizado");

    let mut current_card = column![
        row![
            icon_badge(theme, icons::image().clone(), source.is_some(), 34.0),
            Space::new().width(10),
            column![
                strong(theme, current_title, 13.0, theme.text_primary()),
                text(
                    theme,
                    match (source, &app.wallpaper_info) {
                        (Some(_), Some(info)) => format!(
                            "{} · {} · original guardado pelo RDE",
                            info.kind.label(),
                            info.dimensions_label()
                        ),
                        (Some(_), None) => {
                            "Arquivo original guardado; o ajuste será refeito ao abrir a sessão."
                                .to_string()
                        }
                        (None, _) => {
                            "O fundo padrão do tema do Pila é usado no desktop.".to_string()
                        }
                    },
                    11.0,
                    theme.text_muted(),
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .width(Length::Fill);
    if let Some(source) = source {
        current_card = current_card
            .push(Space::new().height(10))
            .push(menu_divider(theme))
            .push(Space::new().height(8))
            .push(info_line(theme, "Original", source.to_string()));
    }

    let path_input = text_input(
        "/caminho/para/imagem.png, .gif, .avif, .webm ou .mp4",
        &app.wallpaper_input,
    )
    .font(ui_font(&theme.tokens))
    .on_input(Message::WallpaperPathChanged)
    .on_submit(Message::ApplyWallpaper)
    .padding(Padding::from([9.0, 12.0]))
    .width(Length::Fill)
    .style(move |_, status| {
        let mut st = style::text_input(theme, theme.radius_button());
        if matches!(status, text_input::Status::Focused { .. }) {
            st.border.color = theme.accent();
        }
        st
    });

    let apply_button = text_button(
        theme,
        if app.wallpaper_busy {
            "Processando…"
        } else {
            "Aplicar papel de parede"
        },
        ButtonTone::Primary,
        (!app.wallpaper_busy).then_some(Message::ApplyWallpaper),
    );
    let clear_button = text_button(
        theme,
        "Remover personalizado",
        ButtonTone::Ghost,
        source.map(|_| Message::ClearWallpaper),
    );

    let mut choose_card = column![
        row![path_input, apply_button]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        Space::new().height(8),
        row![
            text(
                theme,
                "Formatos: PNG, JPG, WebP, BMP, TIFF, GIF, AVIF, WebM e MP4. O arquivo original é copiado para a pasta de dados do RDE e nunca é alterado.",
                11.0,
                theme.text_muted(),
            ),
            Space::new().width(Length::Fill),
            clear_button,
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ]
    .width(Length::Fill);
    if let Some(status) = status_text(theme, app.wallpaper_status.as_ref()) {
        choose_card = choose_card.push(Space::new().height(8)).push(status);
    }

    let fit_button = |fit: WallpaperFit| {
        text_button(
            theme,
            fit.label(),
            if app.config.wallpaper.fit == fit {
                ButtonTone::Primary
            } else {
                ButtonTone::Ghost
            },
            Some(Message::SetWallpaperFit(fit)),
        )
    };

    column![
        section_label(theme, "ATUAL"),
        Space::new().height(6),
        subtle_card(theme, current_card),
        Space::new().height(16),
        section_label(theme, "ESCOLHER ARQUIVO"),
        Space::new().height(6),
        subtle_card(theme, choose_card),
        Space::new().height(16),
        section_label(theme, "AJUSTE À RESOLUÇÃO DO MONITOR"),
        Space::new().height(6),
        subtle_card(
            theme,
            column![
                text(
                    theme,
                    "A versão exibida é gerada no tamanho exato (em pixels físicos) de cada monitor; se a resolução mudar, ela é refeita a partir do original. Imagens animadas e vídeos são reproduzidos por ffmpeg.",
                    11.5,
                    theme.text_muted(),
                ),
                Space::new().height(10),
                row![
                    fit_button(WallpaperFit::Fill),
                    fit_button(WallpaperFit::Fit),
                ]
                .spacing(6),
                Space::new().height(6),
                row![
                    fit_button(WallpaperFit::Stretch),
                    fit_button(WallpaperFit::Center),
                ]
                .spacing(6),
            ]
            .width(Length::Fill),
        ),
    ]
    .width(Length::Fill)
    .into()
}

fn monitors<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let mut body = column![].spacing(12).width(Length::Fill);

    body = body.push(
        row![
            section_label(theme, "MONITORES CONECTADOS"),
            Space::new().width(Length::Fill),
            text_button(
                theme,
                "Atualizar",
                ButtonTone::Ghost,
                Some(Message::RefreshMonitors),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    if let Some(status) = status_text(theme, app.monitors_status.as_ref()) {
        body = body.push(status);
    }

    if app.monitors.is_empty() {
        body = body.push(subtle_card(
            theme,
            column![
                strong(
                    theme,
                    "Nenhum monitor listado",
                    12.5,
                    theme.text_primary()
                ),
                Space::new().height(4),
                text(
                    theme,
                    "O compositor precisa oferecer wlr-output-management (Pila oferece). Fora de uma sessão Wayland do Pila, não há monitores para configurar.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
    }

    for (index, (monitor, draft)) in app
        .monitors
        .iter()
        .zip(app.monitor_drafts.iter())
        .enumerate()
    {
        let resolutions: Vec<ResolutionChoice> = monitor
            .resolutions()
            .into_iter()
            .map(|(width, height)| ResolutionChoice {
                width,
                height,
                label: format!("{width} × {height}"),
            })
            .collect();
        let selected_resolution = ResolutionChoice {
            width: draft.width,
            height: draft.height,
            label: format!("{} × {}", draft.width, draft.height),
        };
        let refreshes: Vec<RefreshChoice> = monitor
            .refreshes_for(draft.width, draft.height)
            .into_iter()
            .map(|refresh_mhz| RefreshChoice {
                width: draft.width,
                height: draft.height,
                refresh_mhz,
                label: rde_platform::monitors::format_refresh(refresh_mhz),
            })
            .collect();
        let selected_refresh = RefreshChoice {
            width: draft.width,
            height: draft.height,
            refresh_mhz: draft.refresh_mhz,
            label: rde_platform::monitors::format_refresh(draft.refresh_mhz),
        };

        let subtitle = format!(
            "{} · posição {},{} · escala {}",
            monitor.name, monitor.position.0, monitor.position.1, monitor.scale
        );

        let resolution_picker = pick_list(
            resolutions,
            Some(selected_resolution),
            move |choice: ResolutionChoice| Message::SetMonitorResolution {
                index,
                width: choice.width,
                height: choice.height,
            },
        )
        .width(Length::Fill)
        .text_size(12.0)
        .padding(Padding::from([7.0, 10.0]));

        let refresh_picker = pick_list(
            refreshes,
            Some(selected_refresh),
            move |choice: RefreshChoice| Message::SetMonitorRefresh {
                index,
                refresh_mhz: choice.refresh_mhz,
            },
        )
        .width(Length::Fill)
        .text_size(12.0)
        .padding(Padding::from([7.0, 10.0]));

        let card_content = column![
            row![
                icon_badge(theme, icons::monitor().clone(), draft.enabled, 34.0),
                Space::new().width(10),
                column![
                    strong(theme, monitor.title(), 13.0, theme.text_primary()),
                    text(theme, subtitle, 11.0, theme.text_muted()),
                ]
                .spacing(2)
                .width(Length::Fill),
                toggle_switch(theme, draft.enabled),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            Space::new().height(10),
            menu_divider(theme),
            Space::new().height(10),
            row![
                column![
                    text(theme, "Resolução", 11.5, theme.text_muted()),
                    Space::new().height(4),
                    resolution_picker,
                ]
                .width(Length::FillPortion(1)),
                Space::new().width(12),
                column![
                    text(theme, "Taxa de atualização", 11.5, theme.text_muted()),
                    Space::new().height(4),
                    refresh_picker,
                ]
                .width(Length::FillPortion(1)),
            ]
            .width(Length::Fill),
        ]
        .width(Length::Fill);

        let enabled_index = index;
        let card = subtle_card(theme, card_content);
        // Clicar no cabeçalho alterna liga/desliga sem precisar de outro
        // controle: o cartão inteiro do cabeçalho fica coberto pela pressão
        // apenas na área do título? Para não interferir nos pickers, o toggle
        // fica acima e também recebe um botão dedicado abaixo.
        body = body.push(card);
        body = body.push(
            row![
                text_button(
                    theme,
                    if draft.enabled {
                        "Desligar monitor"
                    } else {
                        "Ligar monitor"
                    },
                    ButtonTone::Ghost,
                    Some(Message::ToggleMonitorEnabled(enabled_index)),
                ),
                Space::new().width(Length::Fill),
                text(
                    theme,
                    if draft.enabled {
                        "Monitor ligado"
                    } else {
                        "Monitor desligado"
                    },
                    10.5,
                    theme.text_muted(),
                ),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
    }

    if !app.monitors.is_empty() {
        body = body.push(
            row![
                text_button(
                    theme,
                    if app.monitors_busy {
                        "Aplicando…"
                    } else {
                        "Aplicar configurações"
                    },
                    ButtonTone::Primary,
                    (!app.monitors_busy).then_some(Message::ApplyMonitors),
                ),
                text_button(
                    theme,
                    "Recarregar",
                    ButtonTone::Ghost,
                    Some(Message::RefreshMonitors),
                ),
            ]
            .spacing(8),
        );
    }

    body.into()
}

fn device_choices(devices: &[AudioDevice]) -> Vec<DeviceChoice> {
    devices
        .iter()
        .map(|device| DeviceChoice {
            name: device.name.clone(),
            label: if device.is_default {
                format!("{} (padrão)", device.description)
            } else {
                device.description.clone()
            },
        })
        .collect()
}

fn audio<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let mut body = column![].spacing(12).width(Length::Fill);

    body = body.push(
        row![
            section_label(theme, "DISPOSITIVOS DE SOM"),
            Space::new().width(Length::Fill),
            text_button(
                theme,
                "Atualizar",
                ButtonTone::Ghost,
                Some(Message::RefreshAudio),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    if let Some(status) = status_text(theme, app.audio_status.as_ref()) {
        body = body.push(status);
    }

    let Some(state) = &app.audio else {
        body = body.push(subtle_card(
            theme,
            column![
                strong(theme, "Áudio indisponível", 12.5, theme.text_primary()),
                Space::new().height(4),
                text(
                    theme,
                    "Não foi possível consultar o servidor de áudio. Instale pipewire-pulse/wireplumber (ou pulseaudio) e use 'Atualizar'.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
        return body.into();
    };

    let output_choices = device_choices(&state.outputs);
    let selected_output = state.selected_output().map(|device| DeviceChoice {
        name: device.name.clone(),
        label: if device.is_default {
            format!("{} (padrão)", device.description)
        } else {
            device.description.clone()
        },
    });
    let input_choices = device_choices(&state.inputs);
    let selected_input = state.selected_input().map(|device| DeviceChoice {
        name: device.name.clone(),
        label: if device.is_default {
            format!("{} (padrão)", device.description)
        } else {
            device.description.clone()
        },
    });

    let output_volume_label = if app.audio_output_muted {
        "Mudo".to_string()
    } else {
        format!("{}%", app.audio_output_volume)
    };
    let input_volume_label = if app.audio_input_muted {
        "Mudo".to_string()
    } else {
        format!("{}%", app.audio_input_volume)
    };

    let output_card = column![
        row![
            icon_badge(
                theme,
                icons::volume_high().clone(),
                !app.audio_output_muted,
                32.0
            ),
            Space::new().width(10),
            column![
                strong(theme, "Saída de áudio", 12.5, theme.text_primary()),
                text(
                    theme,
                    "Alto-falantes, fones ou HDMI usados pelos aplicativos.",
                    11.0,
                    theme.text_muted()
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
        Space::new().height(10),
        pick_list(output_choices, selected_output, |choice: DeviceChoice| {
            Message::SelectOutput(choice.name)
        },)
        .width(Length::Fill)
        .text_size(12.0)
        .padding(Padding::from([7.0, 10.0])),
        Space::new().height(12),
        menu_divider(theme),
        Space::new().height(10),
        slider_setting(
            theme,
            "Volume da saída",
            "0–150%; acima de 100% amplifica o sinal.",
            output_volume_label,
            level_slider(
                theme,
                app.audio_output_volume,
                150,
                Message::OutputVolumeSet,
                Message::OutputVolumeApply,
            ),
        ),
        Space::new().height(10),
        toggle_setting(
            theme,
            if app.audio_output_muted {
                icons::volume_mute().clone()
            } else {
                icons::volume_high().clone()
            },
            "Silenciar saída",
            "Muta o dispositivo de saída selecionado.",
            app.audio_output_muted,
            Message::ToggleOutputMute,
        ),
    ]
    .width(Length::Fill);

    let input_card = column![
        row![
            icon_badge(theme, icons::mic().clone(), !app.audio_input_muted, 32.0),
            Space::new().width(10),
            column![
                strong(
                    theme,
                    "Entrada de áudio (microfone)",
                    12.5,
                    theme.text_primary()
                ),
                text(
                    theme,
                    "Microfone ou linha usados em chamadas e gravações.",
                    11.0,
                    theme.text_muted()
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
        Space::new().height(10),
        pick_list(input_choices, selected_input, |choice: DeviceChoice| {
            Message::SelectInput(choice.name)
        },)
        .width(Length::Fill)
        .text_size(12.0)
        .padding(Padding::from([7.0, 10.0])),
        Space::new().height(12),
        menu_divider(theme),
        Space::new().height(10),
        slider_setting(
            theme,
            "Volume do microfone",
            "0–150%; o ganho do microfone selecionado.",
            input_volume_label,
            level_slider(
                theme,
                app.audio_input_volume,
                150,
                Message::InputVolumeSet,
                Message::InputVolumeApply,
            ),
        ),
        Space::new().height(10),
        toggle_setting(
            theme,
            icons::mic().clone(),
            "Silenciar microfone",
            "Muta a entrada selecionada.",
            app.audio_input_muted,
            Message::ToggleInputMute,
        ),
    ]
    .width(Length::Fill);

    body = body
        .push(subtle_card(theme, output_card))
        .push(subtle_card(theme, input_card));
    body.into()
}

fn power<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let mut body = column![].spacing(12).width(Length::Fill);

    body = body.push(
        row![
            section_label(theme, "ENERGIA E BATERIA"),
            Space::new().width(Length::Fill),
            text_button(
                theme,
                "Atualizar",
                ButtonTone::Ghost,
                (!app.power_busy).then_some(Message::RefreshPower),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    if let Some(status) = status_text(theme, app.power_status.as_ref()) {
        body = body.push(status);
    }

    let Some(state) = &app.power else {
        body = body.push(subtle_card(
            theme,
            column![
                strong(
                    theme,
                    "Lendo estado de energia…",
                    12.5,
                    theme.text_primary()
                ),
                Space::new().height(4),
                text(
                    theme,
                    "Consultando bateria, brilho, perfis de energia e capacidades do sistema.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
        return body.into();
    };

    let battery_content: Element<'_, Message> = match &state.battery {
        Some(battery) => {
            let icon = if battery.charging {
                icons::battery_charging().clone()
            } else {
                icons::battery().clone()
            };
            let mut details = column![
                row![
                    icon_badge(theme, icon, battery.charging, 34.0),
                    Space::new().width(10),
                    column![
                        strong(theme, "Bateria", 13.0, theme.text_primary()),
                        text(theme, battery.state.label(), 11.0, theme.text_muted()),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    strong(
                        theme,
                        format!("{}%", battery.percent),
                        16.0,
                        if battery.charging {
                            theme.success()
                        } else {
                            theme.text_primary()
                        },
                    ),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
            ]
            .width(Length::Fill);

            let mut rows: Vec<(&'static str, String)> = Vec::new();
            if let Some(value) = battery.device_label() {
                rows.push(("Modelo", value));
            }
            if let Some(value) = battery.capacity_label() {
                rows.push(("Carga", value));
            }
            if let Some(value) = battery.time_label() {
                rows.push((
                    if battery.charging {
                        "Tempo para completar"
                    } else {
                        "Autonomia estimada"
                    },
                    value,
                ));
            }
            if let Some(value) = battery.power_label() {
                rows.push(("Potência", value));
            }
            if let Some(value) = battery.voltage_label() {
                rows.push(("Tensão", value));
            }
            if let Some(value) = battery.health_percent() {
                rows.push(("Saúde", format!("{value}%")));
            }
            if let Some(value) = battery.cycle_count {
                rows.push(("Ciclos", value.to_string()));
            }
            if let Some(value) = &battery.technology {
                rows.push(("Tecnologia", value.clone()));
            }
            for (label, value) in rows {
                details = details
                    .push(Space::new().height(8))
                    .push(menu_divider(theme))
                    .push(Space::new().height(8))
                    .push(info_line(theme, label, value));
            }
            details.into()
        }
        None => column![
            strong(theme, "Sem bateria detectada", 12.5, theme.text_primary()),
            Space::new().height(4),
            text(
                theme,
                "Este computador não expõe bateria em /sys/class/power_supply. As demais opções de energia continuam disponíveis abaixo.",
                11.5,
                theme.text_muted(),
            ),
        ]
        .width(Length::Fill)
        .into(),
    };
    body = body.push(subtle_card(theme, battery_content));

    body = body.push(section_label(theme, "PERFIL DE ENERGIA"));
    if state.profiles_available {
        let mut buttons = row![].spacing(6);
        for profile in &state.profiles {
            buttons = buttons.push(text_button(
                theme,
                profile.label(),
                if state.active_profile == Some(*profile) {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Ghost
                },
                (!app.power_busy).then_some(Message::SetPowerProfile(*profile)),
            ));
        }
        let active_description = state
            .active_profile
            .map(PowerProfile::description)
            .unwrap_or("Nenhum perfil ativo identificado pelo sistema.");
        body = body.push(subtle_card(
            theme,
            column![
                text(
                    theme,
                    "Controlado pelo power-profiles-daemon. Afeta desempenho, temperatura e consumo.",
                    11.5,
                    theme.text_muted(),
                ),
                Space::new().height(10),
                buttons,
                Space::new().height(8),
                text(theme, active_description, 11.0, theme.text_secondary()),
            ]
            .width(Length::Fill),
        ));
    } else {
        body = body.push(subtle_card(
            theme,
            column![
                strong(
                    theme,
                    "Perfis de energia indisponíveis",
                    12.5,
                    theme.text_primary()
                ),
                Space::new().height(4),
                text(
                    theme,
                    "Instale power-profiles-daemon (comando powerprofilesctl) para alternar entre Economia de energia, Equilibrado e Desempenho.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
    }

    body = body.push(section_label(theme, "BRILHO DA TELA"));
    if state.brightness.is_some() {
        body = body.push(subtle_card(
            theme,
            slider_setting(
                theme,
                "Brilho",
                "0–100%; aplica direto no backlight (ou brightnessctl como alternativa).",
                format!("{}%", app.power_brightness),
                level_slider_range(
                    theme,
                    app.power_brightness,
                    0,
                    100,
                    Message::PowerBrightnessSet,
                    Message::PowerBrightnessApply,
                ),
            ),
        ));
    } else {
        body = body.push(subtle_card(
            theme,
            column![
                strong(theme, "Brilho indisponível", 12.5, theme.text_primary()),
                Space::new().height(4),
                text(
                    theme,
                    "Nenhum backlight gravável em /sys/class/backlight e brightnessctl não está instalado. Em desktops com monitor externo o brilho costuma ser ajustado no próprio monitor.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
    }

    body = body.push(section_label(theme, "AÇÕES DE ENERGIA E SESSÃO"));
    let action_button = |action: PowerAction, tone: ButtonTone| {
        text_button(
            theme,
            action.label(),
            tone,
            (!app.power_busy).then_some(Message::PowerActionRequested(action)),
        )
    };
    let mut primary_row = row![action_button(PowerAction::Lock, ButtonTone::Ghost)].spacing(8);
    if state.capabilities.suspend {
        primary_row = primary_row.push(action_button(PowerAction::Suspend, ButtonTone::Ghost));
    }
    if state.capabilities.hibernate {
        primary_row = primary_row.push(action_button(PowerAction::Hibernate, ButtonTone::Danger));
    }
    let mut secondary_row = row![].spacing(8);
    if state.capabilities.reboot {
        secondary_row = secondary_row.push(action_button(PowerAction::Reboot, ButtonTone::Danger));
    }
    if state.capabilities.power_off {
        secondary_row =
            secondary_row.push(action_button(PowerAction::PowerOff, ButtonTone::Danger));
    }
    let mut actions_card = column![
        text(
            theme,
            "Suspender, hibernar, reiniciar e desligar pedem confirmação e podem solicitar autenticação administrativa. Bloquear a sessão é imediato.",
            11.5,
            theme.text_muted(),
        ),
        Space::new().height(10),
        primary_row,
    ]
    .width(Length::Fill);
    if state.capabilities.reboot || state.capabilities.power_off {
        actions_card = actions_card
            .push(Space::new().height(8))
            .push(secondary_row);
    }
    body = body.push(subtle_card(theme, actions_card));

    if let Some(action) = app.power_confirm {
        body = body.push(subtle_card(
            theme,
            column![
                strong(theme, action.confirm_question(), 12.5, theme.text_primary()),
                Space::new().height(6),
                text(
                    theme,
                    "Confirme para continuar. Feche e salve seus arquivos antes de reiniciar, desligar ou hibernar.",
                    11.0,
                    theme.text_muted(),
                ),
                Space::new().height(10),
                row![
                    text_button(
                        theme,
                        action.confirm_label(),
                        ButtonTone::Danger,
                        (!app.power_busy).then_some(Message::ConfirmPowerAction),
                    ),
                    text_button(
                        theme,
                        "Cancelar",
                        ButtonTone::Ghost,
                        Some(Message::CancelPowerAction),
                    ),
                ]
                .spacing(8),
            ]
            .width(Length::Fill),
        ));
    }

    body.into()
}

fn network_device_icon(device: &NetworkDevice) -> svg::Handle {
    match device.kind.as_str() {
        "wifi" => icons::wifi().clone(),
        "loopback" => icons::home().clone(),
        _ => icons::monitor().clone(),
    }
}

fn network_connection_icon(kind: &str) -> svg::Handle {
    match kind {
        "802-11-wireless" | "wifi" => icons::wifi().clone(),
        "loopback" => icons::home().clone(),
        _ => icons::monitor().clone(),
    }
}

fn network<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let mut body = column![].spacing(12).width(Length::Fill);

    body = body.push(
        row![
            section_label(theme, "REDE E WI-FI"),
            Space::new().width(Length::Fill),
            text_button(
                theme,
                "Atualizar",
                ButtonTone::Ghost,
                (!app.network_busy).then_some(Message::RefreshNetwork),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    if let Some(status) = status_text(theme, app.network_status.as_ref()) {
        body = body.push(status);
    }

    let Some(state) = &app.network else {
        body = body.push(subtle_card(
            theme,
            column![
                strong(
                    theme,
                    "Lendo configuração de rede…",
                    12.5,
                    theme.text_primary()
                ),
                Space::new().height(4),
                text(
                    theme,
                    "Consultando dispositivos, conexões salvas e redes Wi-Fi pelo NetworkManager.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
        return body.into();
    };

    if !state.available {
        body = body.push(subtle_card(
            theme,
            column![
                strong(theme, "NetworkManager indisponível", 12.5, theme.text_primary()),
                Space::new().height(4),
                text(
                    theme,
                    "Não foi possível consultar o nmcli. Instale networkmanager e verifique se o serviço está ativo (systemctl status NetworkManager).",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
        return body.into();
    }

    if !state.devices.is_empty() {
        body = body.push(section_label(theme, "DISPOSITIVOS"));
        for device in &state.devices {
            let connected = device.connected();
            let mut detail = format!("{} · {}", device.kind_label(), device.state);
            if let Some(connection) = &device.connection {
                detail.push_str(&format!(" · {connection}"));
            }
            let disconnect =
                (device.kind != "loopback" && connected && !app.network_busy).then(|| {
                    if device.kind == "wifi" {
                        Message::DisconnectWifi
                    } else {
                        Message::DisconnectNetworkDevice(device.device.clone())
                    }
                });
            body = body.push(subtle_card(
                theme,
                row![
                    icon_badge(theme, network_device_icon(device), connected, 32.0),
                    Space::new().width(10),
                    column![
                        strong(theme, device.device.as_str(), 12.5, theme.text_primary()),
                        text(theme, detail, 11.0, theme.text_muted()),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    text_button(theme, "Desconectar", ButtonTone::Ghost, disconnect),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
            ));
        }
    }

    body = body.push(section_label(theme, "WI-FI"));
    if !state.has_wifi_hardware {
        body = body.push(subtle_card(
            theme,
            column![
                strong(
                    theme,
                    "Nenhum adaptador Wi-Fi detectado",
                    12.5,
                    theme.text_primary()
                ),
                Space::new().height(4),
                text(
                    theme,
                    "Este computador não possui hardware Wi-Fi (ou o driver não expõe /sys/class/net/*/wireless). As conexões cabeadas continuam disponíveis acima.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
    } else {
        let wifi = &state.wifi;
        let mut wifi_col = column![toggle_setting(
            theme,
            icons::wifi().clone(),
            "Rádio Wi-Fi",
            "Liga ou desliga o adaptador Wi-Fi pelo NetworkManager.",
            wifi.enabled,
            Message::NetworkToggleWifi(!wifi.enabled),
        ),]
        .spacing(4)
        .width(Length::Fill);

        if wifi.enabled {
            let connected_label = wifi
                .connected
                .as_deref()
                .map(|ssid| format!("Conectado a {ssid}"))
                .unwrap_or_else(|| "Sem conexão Wi-Fi".to_string());
            let interface_label = wifi
                .interface
                .clone()
                .unwrap_or_else(|| "Nenhuma interface Wi-Fi disponível".to_string());
            wifi_col = wifi_col
                .push(menu_divider(theme))
                .push(Space::new().height(8))
                .push(
                    row![
                        column![
                            strong(theme, connected_label, 12.0, theme.text_primary()),
                            text(theme, interface_label, 11.0, theme.text_muted()),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        text_button(
                            theme,
                            if app.network_busy {
                                "Aguarde…"
                            } else {
                                "Procurar redes"
                            },
                            ButtonTone::Primary,
                            (!app.network_busy).then_some(Message::NetworkScan),
                        ),
                        text_button(
                            theme,
                            "Desconectar",
                            ButtonTone::Ghost,
                            (wifi.connected.is_some() && !app.network_busy)
                                .then_some(Message::DisconnectWifi),
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                );

            if wifi.networks.is_empty() {
                wifi_col = wifi_col.push(Space::new().height(10)).push(text(
                    theme,
                    "Nenhuma rede listada. Use 'Procurar redes' para iniciar uma varredura.",
                    11.0,
                    theme.text_muted(),
                ));
            } else {
                wifi_col = wifi_col
                    .push(Space::new().height(10))
                    .push(menu_divider(theme))
                    .push(Space::new().height(8));
                for net in &wifi.networks {
                    let selected = app.network_selected_ssid.as_deref() == Some(net.ssid.as_str());
                    let security = if net.secured { "Protegida" } else { "Aberta" };
                    let status = format!(
                        "{}% de sinal · {}{}",
                        net.signal,
                        security,
                        if net.active { " · Conectada" } else { "" }
                    );
                    let action: Element<'_, Message> = if selected {
                        text(theme, "Selecionada", 11.0, theme.accent())
                    } else {
                        text_button(
                            theme,
                            "Selecionar",
                            ButtonTone::Ghost,
                            Some(Message::SelectWifiNetwork(net.ssid.clone())),
                        )
                    };
                    wifi_col = wifi_col.push(
                        row![
                            icons::icon(
                                if net.active {
                                    icons::wifi().clone()
                                } else if net.secured {
                                    icons::lock().clone()
                                } else {
                                    icons::wifi_off().clone()
                                },
                                15.0,
                                if net.active {
                                    theme.success()
                                } else {
                                    theme.text_muted()
                                },
                            ),
                            Space::new().width(8),
                            column![
                                strong(theme, net.ssid.as_str(), 12.0, theme.text_primary()),
                                text(theme, status, 11.0, theme.text_muted()),
                            ]
                            .spacing(1)
                            .width(Length::Fill),
                            action,
                        ]
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                    );
                    wifi_col = wifi_col.push(Space::new().height(6));
                }
            }

            if let Some(selected_ssid) = app.network_selected_ssid.clone() {
                let secured = wifi
                    .networks
                    .iter()
                    .find(|net| net.ssid == selected_ssid)
                    .is_some_and(|net| net.secured);
                let password_input = text_input(
                    if secured {
                        "Senha da rede (vazio = usar conexão salva)"
                    } else {
                        "Senha (redes abertas podem ficar sem senha)"
                    },
                    &app.network_password,
                )
                .secure(true)
                .font(ui_font(&theme.tokens))
                .on_input(Message::WifiPasswordChanged)
                .on_submit(Message::ConnectWifi)
                .padding(Padding::from([9.0, 12.0]))
                .width(Length::Fill)
                .style(move |_, status| {
                    let mut st = style::text_input(theme, theme.radius_button());
                    if matches!(status, text_input::Status::Focused { .. }) {
                        st.border.color = theme.accent();
                    }
                    st
                });

                wifi_col = wifi_col
                    .push(menu_divider(theme))
                    .push(Space::new().height(10))
                    .push(strong(
                        theme,
                        format!("Conectar a {selected_ssid}"),
                        12.5,
                        theme.text_primary(),
                    ))
                    .push(Space::new().height(6))
                    .push(password_input)
                    .push(Space::new().height(8))
                    .push(
                        row![
                            text_button(
                                theme,
                                if app.network_busy {
                                    "Conectando…"
                                } else {
                                    "Conectar"
                                },
                                ButtonTone::Primary,
                                (!app.network_busy).then_some(Message::ConnectWifi),
                            ),
                            text_button(
                                theme,
                                "Cancelar",
                                ButtonTone::Ghost,
                                Some(Message::CancelWifiSelection),
                            ),
                        ]
                        .spacing(8),
                    );
            }
        }

        body = body.push(subtle_card(theme, wifi_col));
    }

    if !state.connections.is_empty() {
        body = body.push(section_label(theme, "CONEXÕES SALVAS"));
        let mut conn_col = column![].spacing(2).width(Length::Fill);
        for connection in &state.connections {
            let activate_message = if connection.active {
                Message::DeactivateConnection(connection.name.clone())
            } else {
                Message::ActivateConnection(connection.name.clone())
            };
            conn_col = conn_col
                .push(
                    row![
                        icon_badge(
                            theme,
                            network_connection_icon(&connection.kind),
                            connection.active,
                            30.0
                        ),
                        Space::new().width(10),
                        column![
                            strong(theme, connection.name.as_str(), 12.0, theme.text_primary()),
                            text(
                                theme,
                                format!(
                                    "{} · {}",
                                    connection.kind_label(),
                                    if connection.active {
                                        "Ativa"
                                    } else {
                                        "Inativa"
                                    }
                                ),
                                11.0,
                                theme.text_muted(),
                            ),
                        ]
                        .spacing(1)
                        .width(Length::Fill),
                        text_button(
                            theme,
                            if connection.active {
                                "Desativar"
                            } else {
                                "Ativar"
                            },
                            ButtonTone::Ghost,
                            (!app.network_busy).then_some(activate_message),
                        ),
                        text_button(
                            theme,
                            "Esquecer",
                            ButtonTone::Danger,
                            (!app.network_busy).then_some(Message::ForgetConnectionRequested(
                                connection.name.clone(),
                            )),
                        ),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .push(Space::new().height(4));
        }
        body = body.push(subtle_card(theme, conn_col));
    }

    if let Some(name) = &app.network_confirm_forget {
        body = body.push(subtle_card(
            theme,
            column![
                strong(
                    theme,
                    format!("Remover a conexão salva «{name}»?"),
                    12.5,
                    theme.text_primary()
                ),
                Space::new().height(4),
                text(
                    theme,
                    "O perfil e a senha guardada serão apagados do NetworkManager. Esta ação não pode ser desfeita.",
                    11.0,
                    theme.text_muted(),
                ),
                Space::new().height(10),
                row![
                    text_button(
                        theme,
                        "Remover",
                        ButtonTone::Danger,
                        (!app.network_busy).then_some(Message::ConfirmForgetConnection),
                    ),
                    text_button(
                        theme,
                        "Cancelar",
                        ButtonTone::Ghost,
                        Some(Message::CancelForgetConnection),
                    ),
                ]
                .spacing(8),
            ]
            .width(Length::Fill),
        ));
    }

    body.into()
}

fn bluetooth<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let mut body = column![].spacing(12).width(Length::Fill);

    body = body.push(
        row![
            section_label(theme, "BLUETOOTH"),
            Space::new().width(Length::Fill),
            text_button(
                theme,
                "Atualizar",
                ButtonTone::Ghost,
                (!app.bluetooth_busy).then_some(Message::RefreshBluetooth),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    if let Some(status) = status_text(theme, app.bluetooth_status.as_ref()) {
        body = body.push(status);
    }

    let Some(state) = &app.bluetooth else {
        body = body.push(subtle_card(
            theme,
            column![
                strong(theme, "Consultando Bluetooth…", 12.5, theme.text_primary()),
                Space::new().height(4),
                text(
                    theme,
                    "Lendo o adaptador e os dispositivos conhecidos pelo BlueZ.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
        return body.into();
    };

    if !state.available {
        body = body.push(subtle_card(
            theme,
            column![
                strong(theme, "Bluetooth indisponível", 12.5, theme.text_primary()),
                Space::new().height(4),
                text(
                    theme,
                    "Instale bluez e bluez-utils (comando bluetoothctl) e verifique se o serviço está ativo (systemctl status bluetooth). Sem um controlador, esta página não tem o que configurar.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
        return body.into();
    }

    let adapter = column![
        row![
            icon_badge(theme, icons::bluetooth().clone(), state.powered, 34.0),
            Space::new().width(10),
            column![
                strong(
                    theme,
                    state
                        .controller_name
                        .as_deref()
                        .unwrap_or("Adaptador Bluetooth"),
                    13.0,
                    theme.text_primary()
                ),
                text(
                    theme,
                    format!(
                        "{} · {}",
                        state.status_label(),
                        state
                            .controller_address
                            .as_deref()
                            .unwrap_or("endereço desconhecido")
                    ),
                    11.0,
                    theme.text_muted()
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
        Space::new().height(10),
        menu_divider(theme),
        Space::new().height(6),
        toggle_setting(
            theme,
            icons::bluetooth().clone(),
            "Adaptador ligado",
            "Liga ou desliga o rádio Bluetooth e todos os dispositivos conectados.",
            state.powered,
            Message::BluetoothRun(BluetoothCommand::TogglePower(!state.powered)),
        ),
        toggle_setting(
            theme,
            icons::eye().clone(),
            "Detectável por outros dispositivos",
            "Permite que celulares e periféricos encontrem este computador.",
            state.discoverable,
            Message::BluetoothRun(BluetoothCommand::SetDiscoverable(!state.discoverable)),
        ),
        toggle_setting(
            theme,
            icons::check().clone(),
            "Aceitar novos pareamentos",
            "Habilita o pareamento de novos dispositivos.",
            state.pairable,
            Message::BluetoothRun(BluetoothCommand::SetPairable(!state.pairable)),
        ),
    ]
    .width(Length::Fill);
    body = body.push(subtle_card(theme, adapter));

    body = body.push(
        row![
            text_button(
                theme,
                if app.bluetooth_busy {
                    "Aguarde…"
                } else {
                    "Procurar dispositivos"
                },
                ButtonTone::Primary,
                (state.powered && !app.bluetooth_busy)
                    .then_some(Message::BluetoothRun(BluetoothCommand::Scan)),
            ),
            text(
                theme,
                if state.powered {
                    "A varredura leva cerca de 6 segundos e atualiza os dispositivos conhecidos."
                } else {
                    "Ligue o adaptador para procurar dispositivos próximos."
                },
                11.0,
                theme.text_muted(),
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    body = body.push(section_label(theme, "DISPOSITIVOS CONHECIDOS"));
    if state.devices.is_empty() {
        body = body.push(subtle_card(
            theme,
            column![
                strong(theme, "Nenhum dispositivo conhecido", 12.5, theme.text_primary()),
                Space::new().height(4),
                text(
                    theme,
                    "Use 'Procurar dispositivos' para encontrar fones, teclados, controles e outros aparelhos próximos.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
    } else {
        for device in &state.devices {
            body = body.push(bluetooth_device_card(theme, app, state.powered, device));
        }
    }

    if let Some(address) = &app.bluetooth_confirm_remove {
        let name = state
            .devices
            .iter()
            .find(|device| &device.address == address)
            .map(BluetoothDevice::display_name)
            .unwrap_or(address.as_str());
        body = body.push(subtle_card(
            theme,
            column![
                strong(
                    theme,
                    format!("Remover o dispositivo «{name}»?"),
                    12.5,
                    theme.text_primary()
                ),
                Space::new().height(4),
                text(
                    theme,
                    "O pareamento e as chaves Bluetooth serão apagados. Você poderá parear novamente depois.",
                    11.0,
                    theme.text_muted(),
                ),
                Space::new().height(10),
                row![
                    text_button(
                        theme,
                        "Remover",
                        ButtonTone::Danger,
                        (!app.bluetooth_busy).then_some(Message::ConfirmBluetoothRemove),
                    ),
                    text_button(
                        theme,
                        "Cancelar",
                        ButtonTone::Ghost,
                        Some(Message::CancelBluetoothRemove),
                    ),
                ]
                .spacing(8),
            ]
            .width(Length::Fill),
        ));
    }

    body.into()
}

fn bluetooth_device_card<'a>(
    theme: &'a RdeTheme,
    app: &'a SettingsApp,
    adapter_powered: bool,
    device: &'a BluetoothDevice,
) -> Element<'a, Message> {
    let can_interact = !app.bluetooth_busy;
    let mut controls = row![].spacing(6);
    if device.connected {
        controls = controls.push(text_button(
            theme,
            "Desconectar",
            ButtonTone::Ghost,
            can_interact.then(|| {
                Message::BluetoothRun(BluetoothCommand::Disconnect(device.address.clone()))
            }),
        ));
    } else if device.paired {
        controls = controls.push(text_button(
            theme,
            "Conectar",
            ButtonTone::Primary,
            (can_interact && adapter_powered)
                .then(|| Message::BluetoothRun(BluetoothCommand::Connect(device.address.clone()))),
        ));
    }
    if !device.paired {
        controls = controls.push(text_button(
            theme,
            "Parear",
            ButtonTone::Primary,
            (can_interact && adapter_powered)
                .then(|| Message::BluetoothRun(BluetoothCommand::Pair(device.address.clone()))),
        ));
    }
    if device.paired {
        controls = controls.push(text_button(
            theme,
            if device.trusted {
                "Remover confiança"
            } else {
                "Confiar"
            },
            ButtonTone::Ghost,
            can_interact.then(|| {
                Message::BluetoothRun(BluetoothCommand::SetTrusted(
                    device.address.clone(),
                    !device.trusted,
                ))
            }),
        ));
    }
    controls = controls.push(text_button(
        theme,
        "Remover",
        ButtonTone::Danger,
        can_interact.then(|| Message::BluetoothRemoveRequested(device.address.clone())),
    ));

    let mut status = Vec::new();
    if device.connected {
        status.push("Conectado");
    } else if device.paired {
        status.push("Pareado");
    } else {
        status.push("Disponível");
    }
    if device.trusted {
        status.push("Confiável");
    }
    if device.blocked {
        status.push("Bloqueado");
    }

    subtle_card(
        theme,
        row![
            icon_badge(
                theme,
                icons::bluetooth().clone(),
                device.connected || device.paired,
                32.0
            ),
            Space::new().width(10),
            column![
                strong(theme, device.display_name(), 12.5, theme.text_primary()),
                text(
                    theme,
                    format!("{} · {}", device.address, status.join(" · ")),
                    11.0,
                    theme.text_muted(),
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
            controls,
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
}

fn default_role_icon(role: DefaultRole) -> svg::Handle {
    match role {
        DefaultRole::Web => icons::grid_apps().clone(),
        DefaultRole::Email => icons::file_text().clone(),
        DefaultRole::Files => icons::folder().clone(),
        DefaultRole::Video => icons::video().clone(),
        DefaultRole::Audio => icons::music().clone(),
        DefaultRole::Image => icons::image().clone(),
        DefaultRole::Text => icons::file_text().clone(),
    }
}

fn default_apps<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let mut body = column![].spacing(12).width(Length::Fill);

    body = body.push(
        row![
            section_label(theme, "APLICATIVOS PADRÃO"),
            Space::new().width(Length::Fill),
            text_button(
                theme,
                "Atualizar",
                ButtonTone::Ghost,
                (!app.defaults_busy).then_some(Message::RefreshDefaults),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    if let Some(status) = status_text(theme, app.defaults_status.as_ref()) {
        body = body.push(status);
    }

    let Some(state) = &app.defaults else {
        body = body.push(subtle_card(
            theme,
            column![
                strong(
                    theme,
                    "Carregando aplicativos padrão…",
                    12.5,
                    theme.text_primary()
                ),
                Space::new().height(4),
                text(
                    theme,
                    "Lendo as associações XDG e o catálogo de aplicativos instalados.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
        return body.into();
    };

    if !state.xdg_available {
        body = body.push(subtle_card(
            theme,
            column![
                strong(theme, "xdg-mime não encontrado", 12.5, theme.text_primary()),
                Space::new().height(4),
                text(
                    theme,
                    "As associações ainda podem ser gravadas em mimeapps.list, mas a leitura do padrão atual pode ficar incompleta até instalar xdg-utils.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
    }

    for role_state in &state.roles {
        let role = role_state.role;
        let selected = role_state.current.as_ref().map(|current| {
            role_state
                .candidates
                .iter()
                .find(|candidate| candidate.id.eq_ignore_ascii_case(current))
                .cloned()
                .unwrap_or_else(|| DefaultCandidate {
                    id: current.clone(),
                    name: role_state
                        .current_name
                        .clone()
                        .unwrap_or_else(|| current.clone()),
                })
        });
        let choices = role_state.candidates.clone();
        let picker = pick_list(choices, selected, move |choice: DefaultCandidate| {
            Message::SetDefaultApp(role, choice.id)
        })
        .width(Length::Fill)
        .text_size(12.0)
        .padding(Padding::from([7.0, 10.0]));
        let clear_button = text_button(
            theme,
            "Limpar",
            ButtonTone::Ghost,
            (role_state.current.is_some() && !app.defaults_busy)
                .then_some(Message::ClearDefaultApp(role)),
        );

        let card = column![
            row![
                icon_badge(
                    theme,
                    default_role_icon(role),
                    role_state.current.is_some(),
                    32.0
                ),
                Space::new().width(10),
                column![
                    strong(theme, role.label(), 12.5, theme.text_primary()),
                    text(theme, role.description(), 11.0, theme.text_muted()),
                ]
                .spacing(2)
                .width(Length::Fill),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
            Space::new().height(10),
            row![picker, clear_button]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
        ]
        .width(Length::Fill);
        body = body.push(subtle_card(theme, card));
    }

    body = body.push(subtle_card(
        theme,
        column![
            strong(theme, "Como funciona", 12.5, theme.text_primary()),
            Space::new().height(4),
            text(
                theme,
                "As escolhas são gravadas em ~/.config/mimeapps.list, na seção [Default Applications], e valem para o shell, xdg-open e os demais aplicativos. 'Limpar' remove apenas as associações personalizadas do papel, voltando ao padrão do sistema.",
                11.5,
                theme.text_muted(),
            ),
            Space::new().height(8),
            info_line(theme, "Arquivo", state.config_file.clone()),
        ]
        .width(Length::Fill),
    ));

    body.into()
}

fn account<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let mut body = column![].spacing(12).width(Length::Fill);

    body = body.push(
        row![
            section_label(theme, "CONTA"),
            Space::new().width(Length::Fill),
            text_button(
                theme,
                "Atualizar",
                ButtonTone::Ghost,
                (!app.account_busy).then_some(Message::RefreshAccount),
            ),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    );

    if let Some(status) = status_text(theme, app.account_status.as_ref()) {
        body = body.push(status);
    }

    let Some(state) = &app.account else {
        body = body.push(subtle_card(
            theme,
            column![
                strong(theme, "Carregando conta…", 12.5, theme.text_primary()),
                Space::new().height(4),
                text(
                    theme,
                    "Lendo nome, grupos e informações da sessão do usuário atual.",
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .width(Length::Fill),
        ));
        return body.into();
    };

    body = body.push(subtle_card(
        theme,
        row![
            icon_badge(theme, icons::user().clone(), true, 44.0),
            Space::new().width(12),
            column![
                strong(
                    theme,
                    state.display_name().to_string(),
                    16.0,
                    theme.text_primary()
                ),
                text(
                    theme,
                    format!("@{} · {}", state.username, state.is_administrator_label()),
                    11.5,
                    theme.text_muted(),
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
    ));

    body = body.push(section_label(theme, "INFORMAÇÕES DA CONTA"));
    let mut session_parts: Vec<String> = Vec::new();
    if let Some(value) = &state.session_type {
        session_parts.push(value.clone());
    }
    if let Some(value) = &state.desktop {
        session_parts.push(value.clone());
    }
    if let Some(value) = &state.session_id {
        session_parts.push(format!("sessão {value}"));
    }
    let session = if session_parts.is_empty() {
        "—".to_string()
    } else {
        session_parts.join(" · ")
    };
    let rows: Vec<(&'static str, String)> = vec![
        ("Usuário", state.username.clone()),
        (
            "Nome completo",
            if state.full_name.trim().is_empty() {
                "Não definido".to_string()
            } else {
                state.full_name.clone()
            },
        ),
        ("UID / GID", format!("{} / {}", state.uid, state.gid)),
        ("Pasta pessoal", state.home.clone()),
        ("Shell", state.shell.clone()),
        (
            "Grupos",
            if state.groups.is_empty() {
                "—".to_string()
            } else {
                state.groups.join(", ")
            },
        ),
        ("Computador", state.hostname.clone()),
        ("Sessão", session),
        ("Permissão", state.is_administrator_label().to_string()),
    ];
    let mut info = column![].width(Length::Fill);
    for (index, (label, value)) in rows.into_iter().enumerate() {
        if index > 0 {
            info = info
                .push(Space::new().height(6))
                .push(menu_divider(theme))
                .push(Space::new().height(6));
        }
        info = info.push(info_line(theme, label, value));
    }
    body = body.push(subtle_card(theme, info));

    body = body.push(section_label(theme, "NOME COMPLETO"));
    let name_input = text_input("Nome completo exibido no sistema", &app.account_name_input)
        .font(ui_font(&theme.tokens))
        .on_input(Message::AccountNameChanged)
        .on_submit(Message::SaveAccountName)
        .padding(Padding::from([9.0, 12.0]))
        .width(Length::Fill)
        .style(move |_, status| {
            let mut st = style::text_input(theme, theme.radius_button());
            if matches!(status, text_input::Status::Focused { .. }) {
                st.border.color = theme.accent();
            }
            st
        });
    body = body.push(subtle_card(
        theme,
        column![
            text(
                theme,
                "Aparece na tela de login, no gerenciador de arquivos e em aplicativos que leem o nome do usuário (campo GECOS). Alterar pede autenticação administrativa pelo Polkit.",
                11.5,
                theme.text_muted(),
            ),
            Space::new().height(10),
            row![
                name_input,
                text_button(
                    theme,
                    if app.account_busy { "Aguarde…" } else { "Salvar nome" },
                    ButtonTone::Primary,
                    (!app.account_busy).then_some(Message::SaveAccountName),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        ]
        .width(Length::Fill),
    ));

    body = body.push(section_label(theme, "ALTERAR SENHA"));
    let new_password = text_input("Nova senha (mínimo de 8 caracteres)", &app.account_password)
        .secure(true)
        .font(ui_font(&theme.tokens))
        .on_input(Message::AccountNewPasswordChanged)
        .on_submit(Message::SaveAccountPassword)
        .padding(Padding::from([9.0, 12.0]))
        .width(Length::Fill)
        .style(move |_, status| {
            let mut st = style::text_input(theme, theme.radius_button());
            if matches!(status, text_input::Status::Focused { .. }) {
                st.border.color = theme.accent();
            }
            st
        });
    let confirm_password = text_input("Confirmar nova senha", &app.account_password_confirm)
        .secure(true)
        .font(ui_font(&theme.tokens))
        .on_input(Message::AccountConfirmPasswordChanged)
        .on_submit(Message::SaveAccountPassword)
        .padding(Padding::from([9.0, 12.0]))
        .width(Length::Fill)
        .style(move |_, status| {
            let mut st = style::text_input(theme, theme.radius_button());
            if matches!(status, text_input::Status::Focused { .. }) {
                st.border.color = theme.accent();
            }
            st
        });
    body = body.push(subtle_card(
        theme,
        column![
            text(
                theme,
                "A nova senha é enviada ao chpasswd pela entrada padrão e nunca é gravada em disco nem exibida na linha de comando. O Polkit confirma sua identidade antes de aplicar.",
                11.5,
                theme.text_muted(),
            ),
            Space::new().height(10),
            new_password,
            Space::new().height(6),
            confirm_password,
            Space::new().height(10),
            text_button(
                theme,
                if app.account_busy { "Aguarde…" } else { "Alterar senha" },
                ButtonTone::Primary,
                (!app.account_busy).then_some(Message::SaveAccountPassword),
            ),
        ]
        .width(Length::Fill),
    ));

    body.into()
}

fn dock<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let icon_size = app.config.dock.icon_size.round().clamp(36.0, 54.0) as u8;
    let margin = app.config.dock.margin.round().clamp(0.0, 64.0) as u8;

    column![
        section_label(theme, "ÍCONES E COMPORTAMENTO"),
        Space::new().height(6),
        subtle_card(
            theme,
            column![
                slider_setting(
                    theme,
                    "Tamanho dos ícones",
                    "Ajusta o tamanho dos ícones na dock (36–54 px).",
                    format!("{icon_size} px"),
                    level_slider_range(
                        theme,
                        icon_size,
                        36,
                        54,
                        Message::DockIconSize,
                        Message::Commit,
                    ),
                ),
                Space::new().height(4),
                menu_divider(theme),
                toggle_setting(
                    theme,
                    icons::grid_apps().clone(),
                    "Ampliar ao passar o ponteiro",
                    "Aumenta o ícone sob o cursor e nos vizinhos.",
                    app.config.dock.magnify,
                    Message::ToggleDockMagnify,
                ),
                menu_divider(theme),
                toggle_setting(
                    theme,
                    icons::check().clone(),
                    "Indicadores de execução",
                    "Mostra um ponto abaixo dos aplicativos abertos.",
                    app.config.dock.show_running_indicators,
                    Message::ToggleDockIndicators,
                ),
            ]
            .spacing(4)
            .width(Length::Fill),
        ),
        Space::new().height(16),
        section_label(theme, "POSICIONAMENTO"),
        Space::new().height(6),
        subtle_card(
            theme,
            slider_setting(
                theme,
                "Margem da dock",
                "Distância entre a dock e a borda inferior da tela (0–64 px).",
                format!("{margin} px"),
                level_slider_range(theme, margin, 0, 64, Message::DockMargin, Message::Commit),
            ),
        ),
    ]
    .width(Length::Fill)
    .into()
}

fn top_bar<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let height = app.config.top_bar.height.round().clamp(24.0, 64.0) as u8;

    column![
        section_label(theme, "DIMENSÕES"),
        Space::new().height(6),
        subtle_card(
            theme,
            slider_setting(
                theme,
                "Altura da barra",
                "Altura da headerbar em pixels (24–64 px).",
                format!("{height} px"),
                level_slider_range(
                    theme,
                    height,
                    24,
                    64,
                    Message::TopBarHeight,
                    Message::Commit,
                ),
            ),
        ),
        Space::new().height(16),
        section_label(theme, "ITENS VISÍVEIS"),
        Space::new().height(6),
        subtle_card(
            theme,
            column![
                toggle_setting(
                    theme,
                    icons::clock().clone(),
                    "Relógio",
                    "Exibe o relógio no centro da barra superior.",
                    app.config.top_bar.show_clock,
                    Message::ToggleShowClock,
                ),
                menu_divider(theme),
                toggle_setting(
                    theme,
                    icons::clock().clone(),
                    "Segundos",
                    "Mostra os segundos junto ao relógio.",
                    app.config.top_bar.show_seconds,
                    Message::ToggleShowSeconds,
                ),
                menu_divider(theme),
                toggle_setting(
                    theme,
                    icons::battery().clone(),
                    "Bateria",
                    "Mostra a carga da bateria e o histórico.",
                    app.config.top_bar.show_battery,
                    Message::ToggleShowBattery,
                ),
                menu_divider(theme),
                toggle_setting(
                    theme,
                    icons::volume_high().clone(),
                    "Volume",
                    "Mostra o volume e abre os controles de som.",
                    app.config.top_bar.show_volume,
                    Message::ToggleShowVolume,
                ),
                menu_divider(theme),
                toggle_setting(
                    theme,
                    icons::wifi().clone(),
                    "Rede",
                    "Mostra o estado da rede e as redes disponíveis.",
                    app.config.top_bar.show_network,
                    Message::ToggleShowNetwork,
                ),
            ]
            .spacing(2)
            .width(Length::Fill),
        ),
    ]
    .width(Length::Fill)
    .into()
}

fn greeter<'a>(theme: &'a RdeTheme, app: &'a SettingsApp) -> Element<'a, Message> {
    let dim_pct = (app.greeter.background_dim * 100.0)
        .round()
        .clamp(0.0, 85.0) as u8;
    let radius_px = app.greeter.input_radius.round().clamp(6.0, 28.0) as u8;

    let bg_input = text_input(
        "/caminho/para/imagem.png (vazio = fundo sólido do tema)",
        &app.greeter_bg_input,
    )
    .font(ui_font(&theme.tokens))
    .on_input(Message::GreeterBackgroundChanged)
    .padding(Padding::from([9.0, 12.0]))
    .width(Length::Fill)
    .style(move |_, status| {
        let mut st = style::text_input(theme, theme.radius_button());
        if matches!(status, text_input::Status::Focused { .. }) {
            st.border.color = theme.accent();
        }
        st
    });

    let clear_btn = text_button(
        theme,
        "Limpar",
        ButtonTone::Ghost,
        Some(Message::ClearGreeterBackground),
    );

    let mut sync_card_col = column![
        strong(
            theme,
            "Aplicar na tela de login do sistema",
            12.5,
            theme.text_primary()
        ),
        Space::new().height(4),
        text(
            theme,
            "O greetd executa o greeter como usuário 'greeter', sem acesso à sua pasta pessoal. Use 'Aplicar no sistema' para copiar a configuração (e a imagem de fundo) para /etc/rde/.",
            11.5,
            theme.text_muted()
        ),
        Space::new().height(10),
        row![
            text_button(
                theme,
                "Aplicar no sistema",
                ButtonTone::Primary,
                Some(Message::SyncGreeterToSystem),
            ),
            text_button(
                theme,
                "Pré-visualizar",
                ButtonTone::Ghost,
                Some(Message::PreviewGreeter),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .width(Length::Fill);

    if let Some((ok, msg)) = &app.greeter_sync_status {
        sync_card_col = sync_card_col.push(Space::new().height(8));
        sync_card_col = sync_card_col.push(text(
            theme,
            msg.as_str(),
            11.5,
            if *ok { theme.success() } else { theme.danger() },
        ));
    }

    column![
        section_label(theme, "PLANO DE FUNDO"),
        Space::new().height(6),
        subtle_card(
            theme,
            column![
                row![
                    icon_badge(
                        theme,
                        icons::image().clone(),
                        app.greeter.background_image.is_some(),
                        32.0
                    ),
                    Space::new().width(10),
                    column![
                        strong(theme, "Imagem de fundo", 12.5, theme.text_primary()),
                        text(
                            theme,
                            "Caminho de uma imagem PNG/JPG para o fundo da tela de login.",
                            11.0,
                            theme.text_muted()
                        ),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                ]
                .align_y(Alignment::Center),
                Space::new().height(10),
                row![bg_input, clear_btn]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                Space::new().height(12),
                menu_divider(theme),
                Space::new().height(10),
                slider_setting(
                    theme,
                    "Escurecimento do fundo",
                    "Contraste sobre a imagem para manter o texto legível (0–85%).",
                    format!("{dim_pct}%"),
                    level_slider_range(
                        theme,
                        dim_pct,
                        0,
                        85,
                        Message::GreeterBackgroundDim,
                        Message::Commit,
                    ),
                ),
            ]
            .width(Length::Fill),
        ),
        Space::new().height(16),
        section_label(theme, "ESTILO E EXIBIÇÃO"),
        Space::new().height(6),
        subtle_card(
            theme,
            column![
                toggle_setting(
                    theme,
                    icons::clock().clone(),
                    "Relógio na tela de login",
                    "Exibe hora e data centralizadas acima dos usuários.",
                    app.greeter.show_clock,
                    Message::ToggleGreeterClock,
                ),
                menu_divider(theme),
                Space::new().height(10),
                slider_setting(
                    theme,
                    "Arredondamento dos cantos",
                    "Raio dos cantos do campo de senha e cartões de usuário (6–28 px).",
                    format!("{radius_px} px"),
                    level_slider_range(
                        theme,
                        radius_px,
                        6,
                        28,
                        Message::GreeterInputRadius,
                        Message::Commit,
                    ),
                ),
                menu_divider(theme),
                Space::new().height(10),
                row![
                    column![
                        strong(theme, "Tema do greeter", 12.5, theme.text_primary()),
                        text(
                            theme,
                            "Aparência usada quando não há imagem de fundo.",
                            11.0,
                            theme.text_muted()
                        ),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    row![
                        text_button(
                            theme,
                            "Escuro",
                            if app.greeter.theme_mode == ThemeMode::Dark {
                                ButtonTone::Primary
                            } else {
                                ButtonTone::Ghost
                            },
                            Some(Message::SetGreeterThemeMode(ThemeMode::Dark)),
                        ),
                        text_button(
                            theme,
                            "Claro",
                            if app.greeter.theme_mode == ThemeMode::Light {
                                ButtonTone::Primary
                            } else {
                                ButtonTone::Ghost
                            },
                            Some(Message::SetGreeterThemeMode(ThemeMode::Light)),
                        ),
                    ]
                    .spacing(6),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
            ]
            .width(Length::Fill),
        ),
        Space::new().height(16),
        subtle_card(theme, sync_card_col),
    ]
    .width(Length::Fill)
    .into()
}

fn about<'a>(theme: &'a RdeTheme) -> Element<'a, Message> {
    let greeter_file = greeter_config_path()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "indisponível".to_string());
    let config_file = config_path()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "indisponível".to_string());
    let theme_file = theme_path()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "indisponível".to_string());

    column![
        subtle_card(
            theme,
            row![
                icon_badge(theme, icons::rocket().clone(), true, 44.0),
                Space::new().width(12),
                column![
                    strong(theme, "RocketDesktop", 16.0, theme.text_primary()),
                    text(
                        theme,
                        "Sistema de configurações do shell e dos aplicativos.",
                        11.5,
                        theme.text_muted()
                    ),
                ]
                .spacing(3)
                .width(Length::Fill),
                strong(
                    theme,
                    concat!("v", env!("CARGO_PKG_VERSION")),
                    12.0,
                    theme.text_secondary()
                ),
            ]
            .align_y(Alignment::Center)
            .width(Length::Fill),
        ),
        Space::new().height(16),
        section_label(theme, "ARQUIVOS DE CONFIGURAÇÃO"),
        Space::new().height(6),
        subtle_card(
            theme,
            column![
                info_line(theme, "Shell e apps", config_file),
                Space::new().height(8),
                menu_divider(theme),
                Space::new().height(8),
                info_line(theme, "Tema", theme_file),
                Space::new().height(8),
                menu_divider(theme),
                Space::new().height(8),
                info_line(theme, "Tela de login", greeter_file),
            ]
            .width(Length::Fill),
        ),
        Space::new().height(16),
        subtle_card(
            theme,
            column![
                strong(theme, "Edição manual", 12.5, theme.text_primary()),
                Space::new().height(4),
                text(
                    theme,
                    "Os arquivos usam o formato RON e são gravados de forma atômica. Alterações externas são recarregadas pelo shell sem precisar reiniciar a sessão.",
                    11.5,
                    theme.text_muted()
                ),
            ]
            .width(Length::Fill),
        ),
    ]
    .width(Length::Fill)
    .into()
}

fn slider_setting<'a>(
    theme: &'a RdeTheme,
    title: &'a str,
    description: &'a str,
    value: String,
    slider: Element<'a, Message>,
) -> Element<'a, Message> {
    column![
        row![
            column![
                strong(theme, title, 12.5, theme.text_primary()),
                text(theme, description, 11.0, theme.text_muted()),
            ]
            .spacing(2)
            .width(Length::Fill),
            strong(theme, value, 12.0, theme.text_secondary()),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill),
        Space::new().height(2),
        slider,
    ]
    .width(Length::Fill)
    .into()
}

fn toggle_setting<'a>(
    theme: &'a RdeTheme,
    icon: svg::Handle,
    title: &'a str,
    description: &'a str,
    active: bool,
    message: Message,
) -> Element<'a, Message> {
    let content = row![
        icon_badge(theme, icon, active, 32.0),
        Space::new().width(10),
        column![
            strong(theme, title, 12.5, theme.text_primary()),
            text(theme, description, 11.0, theme.text_muted()),
        ]
        .spacing(2)
        .width(Length::Fill),
        toggle_switch(theme, active),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let item = container(button_align(content, Alignment::Start))
        .width(Length::Fill)
        .height(Length::Fixed(52.0))
        .padding(Padding::from([0.0, 6.0]));

    pressable(item, Some(message), move |hover, press| container::Style {
        background: Some(Background::Color(alpha(
            theme.text_primary(),
            0.04 * hover + 0.03 * press,
        ))),
        text_color: Some(theme.text_primary()),
        border: Border {
            radius: theme.radius_button().into(),
            ..Border::default()
        },
        ..container::Style::default()
    })
}

fn info_line<'a>(theme: &'a RdeTheme, label: &'a str, value: String) -> Element<'a, Message> {
    row![
        text(theme, label, 11.5, theme.text_muted()),
        Space::new().width(Length::Fill),
        text(theme, value, 11.0, theme.text_secondary()),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn footer<'a>(theme: &'a RdeTheme, error: Option<&'a str>) -> Element<'a, Message> {
    let (icon, color, label) = match error {
        Some(err) => (
            icons::x().clone(),
            theme.danger(),
            format!("Não foi possível salvar: {err}"),
        ),
        None => (
            icons::check().clone(),
            theme.success(),
            "Alterações salvas automaticamente".to_string(),
        ),
    };

    row![
        icons::icon(icon, 13.0, color),
        Space::new().width(6),
        text(theme, label, 11.0, theme.text_muted()),
    ]
    .align_y(Alignment::Center)
    .into()
}
