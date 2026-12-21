//! A table with its bar floating above it while one of its cells is edited.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector};

use super::leaf::Bar;

pub struct Framed<'a, Message> {
    content: Element<'a, Message>,
    bar: Option<Element<'a, Message>>,
}

impl<'a, Message> Framed<'a, Message> {
    pub fn new(
        content: impl Into<Element<'a, Message>>,
        bar: Option<Element<'a, Message>>,
    ) -> Self {
        Self {
            content: content.into(),
            bar,
        }
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Framed<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        std::iter::once(&self.content)
            .chain(&self.bar)
            .map(Tree::new)
            .collect()
    }

    fn diff(&self, tree: &mut Tree) {
        match &self.bar {
            Some(bar) => tree.diff_children(&[&self.content, bar]),
            None => tree.diff_children(&[&self.content]),
        }
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let content = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(content.size(), vec![content])
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Some(content) = layout.children().next() {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                content,
                cursor,
                viewport,
            );
        }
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
        if let Some(content) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                content,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(content) = layout.children().next() {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                content,
                renderer,
                operation,
            );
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
        layout
            .children()
            .next()
            .map_or_else(mouse::Interaction::default, |content| {
                self.content.as_widget().mouse_interaction(
                    &tree.children[0],
                    content,
                    cursor,
                    viewport,
                    renderer,
                )
            })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        let (content_tree, rest) = tree.children.split_first_mut()?;
        let content_layout = layout.children().next()?;
        let inner = self.content.as_widget_mut().overlay(
            content_tree,
            content_layout,
            renderer,
            viewport,
            translation,
        );
        let (Some(bar), Some(bar_tree)) = (self.bar.as_mut(), rest.first_mut()) else {
            return inner;
        };
        let table = layout.bounds() + translation;
        // Over the part of the table in view, so a long table scrolled down keeps its bar in sight.
        let viewport = super::overlay_area(viewport);
        let shown = table.intersection(&viewport);
        let bar = overlay::Element::new(Box::new(Bar {
            content: bar,
            tree: bar_tree,
            selection: shown.unwrap_or(table),
            top: viewport.y,
            on_escape: None,
            hidden: shown.is_none(),
            at_start: true,
        }));
        Some(match inner {
            Some(inner) => overlay::Group::with_children(vec![bar, inner]).overlay(),
            None => bar,
        })
    }
}

impl<'a, Message: 'a> From<Framed<'a, Message>> for Element<'a, Message> {
    fn from(framed: Framed<'a, Message>) -> Self {
        Element::new(framed)
    }
}
