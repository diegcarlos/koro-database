
use gpui::{
    AnyElement, Context, MouseButton,
    ScrollHandle, SharedString, div, point, prelude::*,
    px,
};

use crate::app_view::{
    RootView,
    ScrollbarDragState, ScrollbarTarget,
};
use crate::theme::ThemePalette;

impl RootView {
    pub(crate) fn render_horizontal_scrollbar(
        &self,
        id_prefix: &'static str,
        handle: &ScrollHandle,
        total_content_width: f32,
        target: ScrollbarTarget,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bounds = handle.bounds();
        let viewport_w = f32::from(bounds.size.width);
        let mut max_x = f32::from(handle.max_offset().x).max(0.0);
        if max_x <= 0.5 && viewport_w > 1.0 && total_content_width > viewport_w {
            max_x = (total_content_width - viewport_w).max(0.0);
        }
        if max_x <= 1.0 || viewport_w <= 1.0 {
            return div().into_any_element();
        }

        let scroll_x = (-f32::from(handle.offset().x)).clamp(0.0, max_x);
        let content_w = viewport_w + max_x;
        let thumb_w = ((viewport_w / content_w) * viewport_w).clamp(40.0, viewport_w);
        let track_travel = (viewport_w - thumb_w).max(1.0);
        let thumb_left = (scroll_x / max_x) * track_travel;
        let is_dragging = matches!(self.scrollbar_drag, Some(d) if d.target == target);
        let origin_x = f32::from(bounds.origin.x);
        let handle_track = handle.clone();

        div()
            .id(SharedString::from(format!("{id_prefix}-track")))
            .h(px(12.0))
            .w_full()
            .flex_shrink_0()
            .bg(palette.surface)
            .border_t_1()
            .border_color(palette.border)
            .relative()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    let mouse_x = f32::from(event.position.x);
                    let rel_x = mouse_x - origin_x - thumb_w * 0.5;
                    let ratio = (rel_x / track_travel).clamp(0.0, 1.0);
                    let new_scroll = ratio * max_x;
                    handle_track.set_offset(point(px(-new_scroll), px(0.0)));
                    this.scrollbar_drag = Some(ScrollbarDragState {
                        target,
                        start_mouse: mouse_x,
                        start_scroll: new_scroll,
                        max_scroll: max_x,
                        track_travel,
                    });
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-thumb")))
                    .absolute()
                    .top(px(2.0))
                    .bottom(px(2.0))
                    .left(px(thumb_left))
                    .w(px(thumb_w))
                    .rounded(px(4.0))
                    .bg(if is_dragging {
                        gpui::Hsla::from(palette.primary)
                    } else {
                        palette.primary_tint(0.55)
                    })
                    .hover(|h| h.bg(palette.primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.scrollbar_drag = Some(ScrollbarDragState {
                                target,
                                start_mouse: f32::from(event.position.x),
                                start_scroll: scroll_x,
                                max_scroll: max_x,
                                track_travel,
                            });
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }

    /// Renderiza uma barra de rolagem vertical clicável e arrastável.
    pub(crate) fn render_vertical_scrollbar(
        &self,
        id_prefix: &'static str,
        handle: &ScrollHandle,
        target: ScrollbarTarget,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bounds = handle.bounds();
        let viewport_h = f32::from(bounds.size.height);
        let max_y = f32::from(handle.max_offset().y).max(0.0);
        if max_y <= 1.0 || viewport_h <= 1.0 {
            return div().into_any_element();
        }

        let scroll_y = (-f32::from(handle.offset().y)).clamp(0.0, max_y);
        let content_h = viewport_h + max_y;
        let thumb_h = ((viewport_h / content_h) * viewport_h).clamp(32.0, viewport_h);
        let track_travel = (viewport_h - thumb_h).max(1.0);
        let thumb_top = (scroll_y / max_y) * track_travel;
        let is_dragging = matches!(self.scrollbar_drag, Some(d) if d.target == target);
        let origin_y = f32::from(bounds.origin.y);
        let handle_track = handle.clone();

        div()
            .id(SharedString::from(format!("{id_prefix}-track")))
            .w(px(12.0))
            .h_full()
            .flex_shrink_0()
            .bg(palette.surface)
            .border_l_1()
            .border_color(palette.border)
            .relative()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    let mouse_y = f32::from(event.position.y);
                    let rel_y = mouse_y - origin_y - thumb_h * 0.5;
                    let ratio = (rel_y / track_travel).clamp(0.0, 1.0);
                    let new_scroll = ratio * max_y;
                    let cur_x = handle_track.offset().x;
                    handle_track.set_offset(point(cur_x, px(-new_scroll)));
                    this.scrollbar_drag = Some(ScrollbarDragState {
                        target,
                        start_mouse: mouse_y,
                        start_scroll: new_scroll,
                        max_scroll: max_y,
                        track_travel,
                    });
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id_prefix}-thumb")))
                    .absolute()
                    .left(px(2.0))
                    .right(px(2.0))
                    .top(px(thumb_top))
                    .h(px(thumb_h))
                    .rounded(px(4.0))
                    .bg(if is_dragging {
                        gpui::Hsla::from(palette.primary)
                    } else {
                        palette.primary_tint(0.55)
                    })
                    .hover(|h| h.bg(palette.primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.scrollbar_drag = Some(ScrollbarDragState {
                                target,
                                start_mouse: f32::from(event.position.y),
                                start_scroll: scroll_y,
                                max_scroll: max_y,
                                track_travel,
                            });
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }

}
