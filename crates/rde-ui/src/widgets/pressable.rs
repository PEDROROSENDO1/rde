//! Widgets de interação com animação contínua.
//!
//! O `button` do iced troca de estilo instantaneamente entre os estados
//! `Hovered`/`Pressed`. Este wrapper desenha o fundo por conta própria e
//! interpola `hover`/`press` em frames de redraw, então o feedback é suave sem
//! precisar de uma mensagem/tick por botão.

use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, renderer};
use iced::widget::container;
use iced::{Background, Color, Element, Event, Length, Rectangle, Size, Vector, mouse, window};
use std::time::{Duration, Instant};

/// Fração de tempo usada para alcançar 63% do novo estado. Valores baixos
/// deixam o botão mais "elástico"; altos, mais sóbrio.
const HOVER_TAU: Duration = Duration::from_millis(70);
const PRESS_TAU: Duration = Duration::from_millis(35);

type StyleFn<'a> = Box<dyn Fn(f32, f32) -> container::Style + 'a>;

struct State {
    hovered: bool,
    pressed: bool,
    hover: f32,
    press: f32,
    last: Instant,
}

impl Default for State {
    fn default() -> Self {
        Self {
            hovered: false,
            pressed: false,
            hover: 0.0,
            press: 0.0,
            last: Instant::now(),
        }
    }
}

impl State {
    fn targets(&self) -> (f32, f32) {
        (
            if self.hovered { 1.0 } else { 0.0 },
            if self.pressed { 1.0 } else { 0.0 },
        )
    }

    fn update(&mut self, now: Instant) -> bool {
        let dt = now.saturating_duration_since(self.last);
        self.last = now;

        let (hover_target, press_target) = self.targets();
        self.hover = approach(self.hover, hover_target, dt, HOVER_TAU);
        self.press = approach(self.press, press_target, dt, PRESS_TAU);

        (self.hover - hover_target).abs() > 0.002 || (self.press - press_target).abs() > 0.002
    }
}

fn approach(value: f32, target: f32, dt: Duration, tau: Duration) -> f32 {
    if dt.is_zero() {
        return value;
    }
    let factor = 1.0 - (-dt.as_secs_f32() / tau.as_secs_f32()).exp();
    let next = value + (target - value) * factor;
    if (next - target).abs() < 0.002 {
        target
    } else {
        next
    }
}

/// Superfície clicável com hover/press animados.
///
/// O conteúdo deve ser um elemento passivo (texto, ícone, `row`); o clique é
/// tratado por este widget. Para tooltip/right-click, envolva o resultado com
/// `tooltip`/`mouse_area` normalmente.
pub struct Pressable<'a, Message> {
    content: Element<'a, Message>,
    on_press: Option<Message>,
    on_press_start: Option<Message>,
    style: StyleFn<'a>,
}

impl<'a, Message> Pressable<'a, Message>
where
    Message: Clone + 'a,
{
    pub fn new(
        content: impl Into<Element<'a, Message>>,
        on_press: Option<Message>,
        style: impl Fn(f32, f32) -> container::Style + 'a,
    ) -> Self {
        Self {
            content: content.into(),
            on_press,
            on_press_start: None,
            style: Box::new(style),
        }
    }

    /// Emite uma mensagem no início do clique (antes de soltar), usado para
    /// iniciar arrastos da Dock/Launchpad.
    pub fn on_press_start(mut self, message: Message) -> Self {
        self.on_press_start = Some(message);
        self
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Pressable<'_, Message>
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
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        if shell.is_event_captured() {
            return;
        }

        let bounds = layout.bounds();
        let over = cursor.is_over(bounds);
        let state = tree.state.downcast_mut::<State>();

        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            if state.update(*now) {
                shell.request_redraw();
            }
            return;
        }

        if over != state.hovered {
            state.hovered = over;
            shell.request_redraw();
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => {
                state.pressed = true;
                shell.capture_event();
                shell.request_redraw();
                if let Some(message) = self.on_press_start.clone() {
                    shell.publish(message);
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                shell.request_redraw();
                if over {
                    shell.capture_event();
                    if let Some(message) = self.on_press.clone() {
                        shell.publish(message);
                    }
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let content = self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        );

        if content == mouse::Interaction::None
            && (self.on_press.is_some() || self.on_press_start.is_some())
            && cursor.is_over(layout.bounds())
        {
            mouse::Interaction::Pointer
        } else {
            content
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if !bounds.intersects(viewport) {
            return;
        }

        let state = tree.state.downcast_ref::<State>();
        let surface = (self.style)(state.hover, state.press);

        if surface.background.is_some()
            || surface.border.width > 0.0
            || surface.shadow.color.a > 0.0
        {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: surface.border,
                    shadow: surface.shadow,
                    snap: surface.snap,
                },
                surface
                    .background
                    .unwrap_or(Background::Color(Color::TRANSPARENT)),
            );
        }

        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            &renderer::Style {
                text_color: surface.text_color.unwrap_or(style.text_color),
            },
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message> From<Pressable<'a, Message>> for Element<'a, Message>
where
    Message: Clone + 'a,
{
    fn from(pressable: Pressable<'a, Message>) -> Self {
        Element::new(pressable)
    }
}
