//! Tile clicável com anel de foco animado ao redor do avatar e cor do nome
//! interpolada no hover. Mantém o visual da tela de login limpo (só avatar e
//! nome) sem o cartão quadrado ao redor.

use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, renderer};
use iced::{Background, Border, Color, Element, Event, Length, Rectangle, Size, mouse, window};
use rde_ui::prelude::{alpha, mix};
use std::time::{Duration, Instant};

const HOVER_TAU: Duration = Duration::from_millis(85);
const PRESS_TAU: Duration = Duration::from_millis(35);
const RING_WIDTH: f32 = 2.0;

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

/// Tile de usuário com hover animado.
pub struct HoverTile<'a, Message> {
    content: Element<'a, Message>,
    on_press: Option<Message>,
    ring_size: f32,
    ring_radius: f32,
    ring_color: Color,
    base_text_color: Color,
    hover_text_color: Color,
}

impl<'a, Message> HoverTile<'a, Message>
where
    Message: Clone + 'a,
{
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        content: impl Into<Element<'a, Message>>,
        on_press: Option<Message>,
        ring_size: f32,
        ring_radius: f32,
        ring_color: Color,
        base_text_color: Color,
        hover_text_color: Color,
    ) -> Self {
        Self {
            content: content.into(),
            on_press,
            ring_size,
            ring_radius,
            ring_color,
            base_text_color,
            hover_text_color,
        }
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for HoverTile<'_, Message>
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
            && self.on_press.is_some()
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
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if !bounds.intersects(viewport) {
            return;
        }

        let state = tree.state.downcast_ref::<State>();
        let text_color = mix(self.base_text_color, self.hover_text_color, state.hover);

        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            &renderer::Style { text_color },
            layout,
            cursor,
            viewport,
        );

        if state.hover > 0.001 {
            let ring_bounds = Rectangle {
                x: bounds.x + (bounds.width - self.ring_size) / 2.0,
                y: bounds.y,
                width: self.ring_size,
                height: self.ring_size,
            };
            renderer.fill_quad(
                renderer::Quad {
                    bounds: ring_bounds,
                    border: Border {
                        color: alpha(self.ring_color, state.hover),
                        width: RING_WIDTH,
                        radius: self.ring_radius.into(),
                    },
                    ..renderer::Quad::default()
                },
                Background::Color(Color::TRANSPARENT),
            );
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: iced::Vector,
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

impl<'a, Message> From<HoverTile<'a, Message>> for Element<'a, Message>
where
    Message: Clone + 'a,
{
    fn from(tile: HoverTile<'a, Message>) -> Self {
        Element::new(tile)
    }
}
