//! Botão circular de controle de janela no estilo dos botões do Pila.
//!
//! O Pila desenha seus próprios controles de título como "bolinhas" coloridas
//! (fechar vermelho, minimizar amarelo, maximizar verde), acinzentadas quando a
//! janela está sem foco e com o glifo escuro apenas no hover. Este widget
//! reproduz esse visual dentro da barra CSD dos apps, onde o iced não consegue
//! variar a cor do ícone filho conforme o hover.

use iced::advanced::svg::{Renderer as _, Svg};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer};
use iced::widget::svg::Handle;
use iced::{Background, Border, Color, Element, Event, Length, Rectangle, Size};

/// Diâmetro da bolinha, em pixels lógicos (mesmo valor do `BUTTON_RADIUS` do
/// Pila: 6,5 de raio).
pub const DOT_DIAMETER: f32 = 13.0;
/// Largura da célula clicável de cada botão (mesmo `BUTTON_WIDTH` do Pila).
pub const BUTTON_CELL_WIDTH: f32 = 26.0;
/// Cor do glifo desenhado no hover (o mesmo tom escuro do Pila).
const GLYPH_COLOR: Color = Color::from_rgb(0.12, 0.12, 0.12);
/// Quanto o preenchimento escurece quando o botão está pressionado.
const SUNKEN: f32 = 0.8;

#[derive(Default)]
struct State {
    hovered: bool,
    pressed: bool,
}

/// Botão circular de 13 px com glifo opcional no hover.
pub struct TrafficButton<Message> {
    icon: Handle,
    active: Color,
    muted: Color,
    focused: bool,
    cell_height: f32,
    on_press: Message,
}

impl<Message> TrafficButton<Message> {
    /// `active` é a cor da bolinha com a janela focada (ou no hover);
    /// `muted` é a cor com a janela sem foco.
    pub fn new(
        icon: Handle,
        active: Color,
        muted: Color,
        focused: bool,
        cell_height: f32,
        on_press: Message,
    ) -> Self {
        Self {
            icon,
            active,
            muted,
            focused,
            cell_height,
            on_press,
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for TrafficButton<Message>
where
    Message: Clone,
{
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        Vec::new()
    }

    fn diff(&self, _tree: &mut Tree) {}

    fn size(&self) -> Size<Length> {
        Size::new(
            Length::Fixed(BUTTON_CELL_WIDTH),
            Length::Fixed(self.cell_height),
        )
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        _limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(Size::new(BUTTON_CELL_WIDTH, self.cell_height))
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        _layout: Layout<'_>,
        _renderer: &iced::Renderer,
        _operation: &mut dyn widget::Operation,
    ) {
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let over = cursor.is_over(bounds);
        let state = tree.state.downcast_mut::<State>();

        if over != state.hovered {
            state.hovered = over;
            shell.request_redraw();
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => {
                state.pressed = true;
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                shell.request_redraw();
                if over {
                    shell.capture_event();
                    shell.publish(self.on_press.clone());
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if !bounds.intersects(viewport) {
            return;
        }

        let state = tree.state.downcast_ref::<State>();
        let sunk = state.pressed && state.hovered;
        let offset_y = if sunk { 1.0 } else { 0.0 };

        // Mesma regra do Pila: colorida quando focada ou em hover; cinza
        // quando a janela está sem foco.
        let mut fill = if state.hovered || self.focused {
            self.active
        } else {
            self.muted
        };
        if sunk {
            fill = Color {
                r: fill.r * SUNKEN,
                g: fill.g * SUNKEN,
                b: fill.b * SUNKEN,
                a: fill.a,
            };
        }

        let center = bounds.center();
        let circle = Rectangle::new(
            iced::Point::new(
                center.x - DOT_DIAMETER / 2.0,
                center.y - DOT_DIAMETER / 2.0 + offset_y,
            ),
            Size::new(DOT_DIAMETER, DOT_DIAMETER),
        );
        renderer.fill_quad(
            renderer::Quad {
                bounds: circle,
                border: Border {
                    radius: (DOT_DIAMETER / 2.0).into(),
                    ..Border::default()
                },
                snap: false,
                ..renderer::Quad::default()
            },
            Background::Color(fill),
        );

        // O glifo só aparece no hover, como nos botões do Pila.
        if state.hovered {
            let glyph_bounds = Rectangle::new(
                iced::Point::new(center.x - 6.0, center.y - 6.0 + offset_y),
                Size::new(12.0, 12.0),
            );
            renderer.draw_svg(
                Svg {
                    handle: self.icon.clone(),
                    color: Some(GLYPH_COLOR),
                    rotation: iced::Radians(0.0),
                    opacity: 1.0,
                },
                glyph_bounds,
                bounds,
            );
        }
    }
}

impl<'a, Message> From<TrafficButton<Message>> for Element<'a, Message>
where
    Message: Clone + 'a,
{
    fn from(button: TrafficButton<Message>) -> Self {
        Element::new(button)
    }
}
