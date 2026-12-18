//! Tile de aplicativo da dock e renderização de ícones já resolvidos.

use crate::icons;
use crate::style;
use crate::theme::RdeTheme;
use iced::widget::{Space, button, container, image, mouse_area};
use iced::{Alignment, ContentFit, Element, Length, Padding};
use iced_shadcn::{TooltipPosition, TooltipProps, tooltip};

use super::controls::text;

/// Altura reservada acima/abaixo do ícone para o hover/pulo da dock.
/// O layout do tile fica com altura constante; só o ícone se desloca.
pub const DOCK_BOUNCE_ROOM: f32 = 14.0;

/// Propriedades do [`app_tile`].
///
/// Uma struct evita a lista de 11 argumentos posicionais e permite adicionar
/// campos novos (estado, badge, atalho) sem quebrar todos os chamadores.
pub struct AppTileProps<'a, Message> {
    pub icon: Element<'a, Message>,
    pub size: f32,
    pub hovered: bool,
    pub running: bool,
    pub focused: bool,
    pub lift: f32,
    /// `None` deixa o tile passivo: a dock/Launchpad trata o clique por fora
    /// para conseguir iniciar um arrasto antes de decidir entre abrir e soltar.
    pub on_press: Option<Message>,
    pub on_right_press: Option<Message>,
    pub tooltip: Option<&'a str>,
}

/// Tile de aplicativo da dock.
pub fn app_tile<'a, Message: Clone + 'a>(
    theme: &'a RdeTheme,
    props: AppTileProps<'a, Message>,
) -> Element<'a, Message> {
    let AppTileProps {
        icon: icon_element,
        size,
        hovered,
        running,
        focused,
        lift,
        on_press,
        on_right_press,
        tooltip: tooltip_label,
    } = props;

    let tile_style = style::app_icon_tile(theme, hovered, running, focused);
    let base = container(icon_element)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .style(move |_| tile_style);

    let button = button(base)
        .padding(0)
        .style(|_, _| button::Style::default());

    let button = match on_press {
        Some(on_press) => button.on_press(on_press),
        None => button,
    };

    let button: Element<'a, Message> = match tooltip_label {
        Some(name) => tooltip(
            button,
            text(theme, name, 11.5, theme.text_primary()),
            TooltipProps::new()
                .position(TooltipPosition::Top)
                .gap(8.0)
                .max_width(240),
            theme.shadcn(),
        ),
        None => button.into(),
    };

    // Padding superior + inferior = DOCK_BOUNCE_ROOM: ao subir `lift` pixels,
    // o espaço logo abaixo cresce na mesma medida e a altura total não muda.
    // Isso evita empurrar os vizinhos e mantém a área de hover estável.
    let lift = lift.clamp(0.0, DOCK_BOUNCE_ROOM);
    let button = container(button).padding(Padding {
        top: DOCK_BOUNCE_ROOM - lift,
        bottom: lift,
        left: 0.0,
        right: 0.0,
    });

    let indicator = if running {
        container(Space::new())
            .width(Length::Fixed(if focused { 7.0 } else { 4.0 }))
            .height(Length::Fixed(4.0))
            .style(move |_| style::running_dot_style(theme, focused))
    } else {
        // Reserva a mesma altura do ponto para o tile não pular ao abrir/fechar.
        container(Space::new())
            .width(Length::Fixed(4.0))
            .height(Length::Fixed(4.0))
    };

    let stack = iced::widget::column![button, indicator]
        .align_x(Alignment::Center)
        .spacing(3);

    match on_right_press {
        Some(message) => mouse_area(stack).on_right_press(message).into(),
        None => stack.into(),
    }
}

/// Renderiza um ícone de app já resolvido.
///
/// A resolução (`freedesktop-icons`) é a parte cara; chamadores que desenham
/// os mesmos apps por frame devem guardar o [`icons::AppIcon`] e usar esta
/// função no caminho de `view`.
pub fn app_icon_resolved<'a, Message: 'a>(
    theme: &RdeTheme,
    icon: &icons::AppIcon,
    size: f32,
) -> Element<'a, Message> {
    // Todos os tipos de ícone ocupam exatamente o mesmo quadrado (`size`).
    // Antes, SVG/fallback tinham `size` e PNG tinha `size * 0.9`, então o
    // conteúdo dos tiles variava de altura e parecia descentralizado.
    let inner: Element<'a, Message> = match icon {
        icons::AppIcon::Svg(handle) => icons::icon_original(handle.clone(), size * 0.86),
        icons::AppIcon::Image(handle) => image_icon(handle.clone(), size * 0.9),
        icons::AppIcon::Fallback(handle) => {
            icons::icon(handle.clone(), size * 0.72, theme.text_primary())
        }
    };

    container(inner)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .center_x(Length::Fixed(size))
        .center_y(Length::Fixed(size))
        .into()
}

/// Renderiza o ícone de um app: tema de ícones do sistema ou fallback.
///
/// Prefira resolver o ícone uma vez e usar [`app_icon_resolved`] no caminho de
/// renderização.
pub fn app_icon<'a, Message: 'a>(
    theme: &RdeTheme,
    app_id: &str,
    icon_path: Option<&str>,
    size: f32,
) -> Element<'a, Message> {
    // A resolução usa faixas fixas de pixels: durante as animações da dock o
    // tamanho varia a cada frame, e sem quantizar o cache criaria um handle
    // novo (e um decode novo) para cada valor intermediário.
    let source_px = app_icon_source_px(size);
    let icon = icons::resolve_app_icon(icon_path.unwrap_or_default(), app_id, source_px);
    app_icon_resolved(theme, &icon, size)
}

/// Faixa de pixels usada para buscar o arquivo de ícone.
pub fn app_icon_source_px(size: f32) -> u16 {
    if size <= 40.0 {
        96
    } else if size <= 56.0 {
        128
    } else {
        160
    }
}

/// Ícone de imagem já carregado (útil quando o cache de ícones existir).
fn image_icon<'a, Message: 'a>(handle: image::Handle, size: f32) -> Element<'a, Message> {
    image(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .content_fit(ContentFit::Contain)
        .into()
}
