//! How the window's parts behave. It knows no pull request, no comment and no git: who draws a text says what
//! it is.

pub mod control;
pub mod dialog;
pub mod drag;
pub mod drop;
pub mod edge;
pub mod field;
pub mod hover;
pub mod list;
pub mod mark;
pub mod menu;
pub mod order;
pub mod popup;
pub mod scroll;
pub mod swipe;
pub mod text;
pub mod toast;
pub mod wrap;
pub mod zoom;

pub use gpui_base::apply_system_reduce_motion;

/// The next frame, so much later.
#[cfg(test)]
fn draws(cx: &mut gpui::VisualTestContext, ms: u64) {
    let mut left = ms;
    loop {
        // No frame is as slow as those that something on its way out waits for.
        let step = left.min(30);
        left -= step;
        cx.executor().advance_clock(std::time::Duration::from_millis(step));
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.refresh();
        });
        cx.run_until_parked();
        if left == 0 {
            break;
        }
    }
}

pub type Handler<A> = std::sync::Arc<dyn Fn(&A, &mut gpui::Window, &mut gpui::App)>;
