//! The same miniature file window illustrates the view choices and wallpaper.
use super::*;
use crate::ui::icon;

impl Workspace {
    pub(super) fn window_preview(&self, window: &Window, mode: ViewMode, compact: bool) -> impl IntoElement {
        let accent = self.accent_hex();
        let bar = |color, height| div().w_full().h(px(height)).rounded_full().bg(color);
        let sidebar = div()
            .flex_none()
            .w(gpui::relative(0.23))
            .h_full()
            .bg(c(SURFACE_PRIMARY))
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(12.))
            .px(gpui::relative(0.05))
            .children((0..4).map(|i| bar(if i == 1 { c(accent) } else { alpha(WHITE, 0.15) }, 4.).when(i == 0, |line| line.mb(px(4.)))));
        let files = div().flex_1().flex().flex_col().justify_center().gap(px(8.)).px(gpui::relative(0.07));
        let files = match mode {
            ViewMode::List => files.children((0..3).map(|_| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon("folder-fill", if compact { 16. } else { 21. }, c(accent)))
                    .child(bar(alpha(WHITE, 0.18), 6.))
            })),
            ViewMode::Grid => files.children((0..2).map(|_| div().flex().justify_around().children((0..3).map(|_| icon("folder-fill", 23., c(accent)))))),
        };
        div()
            .relative()
            .overflow_hidden()
            .w_full()
            .h(px(if compact { 122. } else { 152. }))
            .rounded(px(if compact { 8. } else { 14. }))
            .flex()
            .items_end()
            .justify_center()
            .bg(c(SURFACE_PRIMARY))
            .map(|panel| {
                if self.has_wallpaper() && !self.transparent() {
                    panel.child(self.render_wallpaper(window))
                } else {
                    panel.bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(c(SURFACE_PRIMARY), 0.),
                        gpui::linear_color_stop(c(crate::workspace::appearance::mix(accent, SURFACE_PRIMARY, 0.14)), 1.),
                    ))
                }
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .w(gpui::relative(if compact { 0.78 } else { 0.62 }))
                    .max_w(px(if compact { 220. } else { 356. }))
                    .h(gpui::relative(0.8))
                    .bg(c(SURFACE_SECONDARY))
                    .rounded_t(px(8.))
                    .border_1()
                    .border_b_0()
                    .border_color(alpha(WHITE, 0.12))
                    .overflow_hidden()
                    .child(sidebar)
                    .child(files),
            )
    }
}
