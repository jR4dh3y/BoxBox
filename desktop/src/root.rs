//! The window's root: the workspace, and Quick Look over it. GPUI redraws a
//! view and every view above it when it changes, so Quick Look is the
//! workspace's sibling here, not its child: a playing video or a sliding strip
//! redraws Quick Look alone, and the cached workspace is reused as it was.

use gpui::{div, prelude::*, AnyView, Context, Entity, StyleRefinement, Window};

use crate::workspace::Workspace;

pub(crate) struct Root {
    workspace: Entity<Workspace>,
}

impl Root {
    pub(crate) fn new(workspace: Entity<Workspace>) -> Self {
        Self { workspace }
    }

    #[cfg(test)]
    pub(crate) fn workspace(&self) -> Entity<Workspace> {
        self.workspace.clone()
    }
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::profile::frame_started();
        let look = self.workspace.read(cx).quick_look.clone();
        div()
            .relative()
            .size_full()
            .child(AnyView::from(self.workspace.clone()).cached(StyleRefinement::default().size_full()))
            .children(look)
            .children(crate::profile::frame_marker())
    }
}
