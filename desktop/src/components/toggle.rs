//! `lib/components/ui/Toggle.svelte`.

use gpui::{div, prelude::*, px, App, ClickEvent, ElementId, Window};

use crate::theme::*;

type ChangeHandler = Box<dyn Fn(bool, &ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    checked: bool,
    accent: u32,
    disabled: bool,
    on_change: Option<ChangeHandler>,
}

impl Toggle {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self { id: id.into(), checked, accent: ACCENT, disabled: false, on_change: None }
    }

    pub fn accent(mut self, accent: u32) -> Self {
        self.accent = accent;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the new state.
    pub fn on_change(mut self, handler: impl Fn(bool, &ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Toggle {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let checked = self.checked;
        div()
            .debug_selector({
                let id = self.id.to_string();
                move || id
            })
            .id(self.id)
            .relative()
            .flex_none()
            .h(px(24.))
            .w(px(44.))
            .rounded_full()
            .bg(c(if checked { self.accent } else { SURFACE_TERTIARY }))
            .border_1()
            .border_color(if checked { c(self.accent) } else { alpha(WHITE, 0.28) })
            .when(self.disabled, |el| el.opacity(0.5))
            .when(!self.disabled, |el| el.cursor_pointer())
            .child(
                div()
                    .absolute()
                    .top(px(if checked { 2. } else { 4. }))
                    .left(px(if checked { 22. } else { 4. }))
                    .size(px(if checked { 18. } else { 14. }))
                    .rounded_full()
                    .bg(c(if checked { WHITE } else { TEXT_SECONDARY }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |thumb| thumb.child(crate::ui::icon("check", 14., c(ACCENT_SOLID)))),
            )
            .when_some(self.on_change.filter(|_| !self.disabled), |el, handler| el.on_click(move |event, window, cx| handler(!checked, event, window, cx)))
    }
}
