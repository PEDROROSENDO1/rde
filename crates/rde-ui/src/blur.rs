//! Helper de desfoque de fundo (Wayland `ext-background-effect-v1`) para
//! janelas de aplicativos do RocketDesktop.

use crate::components::{HEADER_BAR_HEIGHT, SIDEBAR_WIDTH};
use iced::{Size, Task, window};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use rde_platform::window_blur::{BlurRect, set_wayland_blur_rects};

/// Aplica na janela o mesmo desfoque da dock atrás da HeaderBar e, quando
/// `has_sidebar` é verdadeiro, também atrás da Sidebar lateral.
pub fn apply_window_blur<Message: Send + 'static>(
    id: window::Id,
    size: Size,
    has_sidebar: bool,
) -> Task<Message> {
    let width = size.width.ceil().max(1.0) as i32;
    let height = size.height.ceil().max(1.0) as i32;
    let header_h = HEADER_BAR_HEIGHT.ceil() as i32;
    let sidebar_w = SIDEBAR_WIDTH.ceil() as i32;

    let mut rects = Vec::with_capacity(if has_sidebar { 2 } else { 1 });
    rects.push(BlurRect {
        x: 0,
        y: 0,
        width,
        height: header_h.min(height),
    });
    if has_sidebar && height > header_h {
        rects.push(BlurRect {
            x: 0,
            y: header_h,
            width: sidebar_w.min(width),
            height: height - header_h,
        });
    }

    window::run(id, move |handle| {
        let (Ok(display), Ok(win)) = (handle.display_handle(), handle.window_handle()) else {
            return;
        };
        if let (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) =
            (display.as_raw(), win.as_raw())
        {
            set_wayland_blur_rects(d.display.as_ptr(), w.surface.as_ptr(), &rects);
        }
    })
    .discard()
}
