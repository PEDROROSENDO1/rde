//! Área de seleção por retângulo ("marquee") para a lista/grade de arquivos.
//!
//! O widget envolve o `scrollable` do conteúdo e só inicia a seleção quando o
//! clique esquerdo cai em área vazia (itens, a barra de rolagem e demais
//! widgets consumidos pelos filhos capturam o evento antes). Enquanto o
//! usuário arrasta, o retângulo translúcido segue o ponteiro e a posição
//! local (relativa ao viewport do conteúdo) é enviada ao app para calcular os
//! itens intersectados.

use crate::app::Message;
use iced::advanced::layout::{Limits, Node};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, renderer};
use iced::{
    Background, Border, Color, Element, Event, Length, Point, Rectangle, Size, Vector, window,
};

const DRAG_THRESHOLD: f32 = 3.0;

#[derive(Debug, Default)]
struct State {
    drag: Option<Drag>,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    start: Point,
    current: Point,
    active: bool,
}

pub struct MarqueeArea<'a> {
    content: Element<'a, Message>,
    accent: Color,
}

impl<'a> MarqueeArea<'a> {
    pub fn new(content: impl Into<Element<'a, Message>>, accent: Color) -> Self {
        Self {
            content: content.into(),
            accent,
        }
    }
}

impl Widget<Message, iced::Theme, iced::Renderer> for MarqueeArea<'_> {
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

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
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
        cursor: iced::mouse::Cursor,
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

        // Filhos (linhas, células, scrollbar) têm prioridade: se o clique foi
        // usado por eles, não iniciamos uma seleção por retângulo.
        if shell.is_event_captured() {
            return;
        }

        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State>();

        match event {
            Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left))
                if state.drag.is_none() =>
            {
                let Some(position) = cursor.position_in(bounds) else {
                    return;
                };
                state.drag = Some(Drag {
                    start: position,
                    current: position,
                    active: false,
                });
                shell.capture_event();
                shell.publish(Message::MarqueeStart(position));
                shell.request_redraw();
            }
            Event::Mouse(iced::mouse::Event::CursorMoved { .. }) => {
                let Some(drag) = &mut state.drag else {
                    return;
                };
                let Some(window_position) = cursor.position() else {
                    return;
                };
                let local = Point::new(window_position.x - bounds.x, window_position.y - bounds.y);
                drag.current = local;
                if !drag.active {
                    let delta = local - drag.start;
                    if delta.x.abs().max(delta.y.abs()) >= DRAG_THRESHOLD {
                        drag.active = true;
                    }
                }
                if drag.active {
                    let current = drag.current;
                    shell.publish(Message::MarqueeMove(current));
                    shell.request_redraw();
                }
            }
            Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                if state.drag.take().is_some() {
                    shell.capture_event();
                    shell.publish(Message::MarqueeEnd);
                    shell.request_redraw();
                }
            }
            Event::Window(window::Event::Unfocused) => {
                if state.drag.take().is_some() {
                    shell.publish(Message::MarqueeEnd);
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );

        let state = tree.state.downcast_ref::<State>();
        let Some(drag) = state.drag else {
            return;
        };
        if !drag.active {
            return;
        }

        let bounds = layout.bounds();
        let min_x = drag.start.x.min(drag.current.x).max(0.0);
        let min_y = drag.start.y.min(drag.current.y).max(0.0);
        let max_x = drag.start.x.max(drag.current.x).min(bounds.width);
        let max_y = drag.start.y.max(drag.current.y).min(bounds.height);
        if max_x <= min_x || max_y <= min_y {
            return;
        }

        let rect = Rectangle {
            x: bounds.x + min_x,
            y: bounds.y + min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        };
        let fill = Color {
            a: 0.16,
            ..self.accent
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds: rect,
                border: Border {
                    color: Color {
                        a: 0.9,
                        ..self.accent
                    },
                    width: 1.0,
                    radius: 2.0.into(),
                },
                ..renderer::Quad::default()
            },
            Background::Color(fill),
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

impl<'a> From<MarqueeArea<'a>> for Element<'a, Message> {
    fn from(area: MarqueeArea<'a>) -> Self {
        Element::new(area)
    }
}
