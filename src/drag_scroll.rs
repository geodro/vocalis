//! Two ways of scrolling with the mouse. Pressing the left button on any spot
//! that is not a control grabs the page, which then follows the pointer.
//! Clicking the wheel starts autoscroll, as in a web browser: the page keeps
//! moving towards the pointer, faster the farther it is from where you clicked,
//! until the next click.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

/// How near to the clicked spot the pointer can rest without scrolling.
const DEAD_ZONE: f32 = 10.;
/// Pixels per second, for each pixel of distance beyond the dead zone.
const SPEED: f32 = 8.;
const MARKER: Pixels = px(24.);

#[derive(Clone, Copy)]
enum Mode {
    /// Where the pointer and the page were when the grab started.
    Grab { pointer_y: Pixels, offset_y: Pixels },
    Auto {
        origin: Point<Pixels>,
        pointer_y: Pixels,
        /// The last time the page was moved.
        moved_at: Instant,
        /// The pointer has left the dead zone at least once.
        steered: bool,
    },
}

#[derive(Clone, Default)]
pub struct DragScroll {
    mode: Rc<Cell<Option<Mode>>>,
}

/// Wraps a control, so that pressing on it does not also grab the page.
pub fn control(child: impl IntoElement) -> Div {
    div()
        // The wrapper must not stop a wide control from shrinking with its row.
        .min_w_0()
        .max_w_full()
        .child(child)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

impl DragScroll {
    /// An invisible layer that moves `handle`'s scroll area. Add it before the
    /// content: listeners run last-painted first, so the controls get to claim
    /// a press before this sees it.
    pub fn layer(&self, handle: &ScrollHandle) -> impl IntoElement {
        let mode = self.mode.clone();
        let marked = self.mode.clone();
        let handle = handle.clone();

        let listeners = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                autoscroll(&mode, &handle, window);
                listen(mode, handle, hitbox, window);
            },
        )
        .absolute()
        .inset_0();

        // Deferred, to be drawn over the content that covers this layer.
        let marker = canvas(|_, _, _| (), move |_, _, window, cx| paint_marker(&marked, window, cx))
            .absolute()
            .size_0();

        div().absolute().inset_0().child(listeners).child(deferred(marker))
    }
}

/// Signed pixels per second for a pointer `distance` pixels below the origin.
fn speed(distance: f32) -> f32 {
    (distance.abs() - DEAD_ZONE).max(0.) * SPEED * distance.signum()
}

/// Puts the page at `y`, kept between the top and the bottom.
fn scroll_to(handle: &ScrollHandle, y: Pixels, window: &mut Window) {
    // Offsets run from 0 at the top down to minus the maximum.
    let y = y.min(px(0.)).max(-handle.max_offset().y);
    let offset = handle.offset();

    if y != offset.y {
        handle.set_offset(point(offset.x, y));
        window.refresh();
    }
}

/// One frame of autoscroll, then asks for the next.
fn autoscroll(mode: &Cell<Option<Mode>>, handle: &ScrollHandle, window: &mut Window) {
    let Some(Mode::Auto { origin, pointer_y, moved_at, steered }) = mode.get() else { return };

    let now = Instant::now();
    // Capped, so that a stalled frame does not make the page jump.
    let elapsed = now.duration_since(moved_at).as_secs_f32().min(0.05);
    let step = speed(f32::from(pointer_y - origin.y)) * elapsed;

    scroll_to(handle, handle.offset().y - px(step), window);
    mode.set(Some(Mode::Auto { origin, pointer_y, moved_at: now, steered }));
    window.request_animation_frame();
}

/// The ring with a dot that shows where autoscroll started.
fn paint_marker(mode: &Cell<Option<Mode>>, window: &mut Window, cx: &mut App) {
    let Some(Mode::Auto { origin, .. }) = mode.get() else { return };

    let circle = |diameter: Pixels, background: Hsla, border: Pixels| {
        let corner = point(origin.x - diameter / 2., origin.y - diameter / 2.);
        quad(
            Bounds::new(corner, size(diameter, diameter)),
            diameter / 2.,
            background,
            border,
            cx.theme().foreground,
            BorderStyle::Solid,
        )
    };

    window.paint_quad(circle(MARKER, cx.theme().background.opacity(0.8), px(1.)));
    window.paint_quad(circle(px(6.), cx.theme().foreground, px(0.)));
}

fn listen(mode: Rc<Cell<Option<Mode>>>, handle: ScrollHandle, hitbox: Hitbox, window: &mut Window) {
    window.on_mouse_event({
        let mode = mode.clone();
        let handle = handle.clone();

        move |event: &MouseDownEvent, phase, window, cx| {
            // The click that ends autoscroll does nothing else.
            if phase == DispatchPhase::Capture {
                if matches!(mode.get(), Some(Mode::Auto { .. })) {
                    mode.set(None);
                    window.refresh();
                    cx.stop_propagation();
                }
                return;
            }

            // The hitbox check leaves open menus, which lie above us, alone.
            if !hitbox.is_hovered(window) || !handle.bounds().contains(&event.position) {
                return;
            }

            match event.button {
                MouseButton::Left => mode.set(Some(Mode::Grab {
                    pointer_y: event.position.y,
                    offset_y: handle.offset().y,
                })),
                MouseButton::Middle => {
                    mode.set(Some(Mode::Auto {
                        origin: event.position,
                        pointer_y: event.position.y,
                        moved_at: Instant::now(),
                        steered: false,
                    }));
                    window.refresh();
                }
                _ => {}
            }
        }
    });

    window.on_mouse_event({
        let mode = mode.clone();

        move |event: &MouseMoveEvent, _, window, _| match mode.get() {
            Some(Mode::Grab { pointer_y, offset_y }) => {
                // Released where we could not see it, such as outside the window.
                if event.pressed_button != Some(MouseButton::Left) {
                    mode.set(None);
                    return;
                }
                scroll_to(&handle, offset_y + event.position.y - pointer_y, window);
            }
            Some(Mode::Auto { origin, moved_at, steered, .. }) => {
                let pointer_y = event.position.y;
                let steered = steered || speed(f32::from(pointer_y - origin.y)) != 0.;
                mode.set(Some(Mode::Auto { origin, pointer_y, moved_at, steered }));
            }
            None => {}
        }
    });

    window.on_mouse_event({
        let mode = mode.clone();

        move |event: &MouseUpEvent, _, window, _| {
            let ends = match mode.get() {
                Some(Mode::Grab { .. }) => event.button == MouseButton::Left,
                // Holding the wheel while steering stops on release; a plain
                // click leaves autoscroll running.
                Some(Mode::Auto { steered, .. }) => steered && event.button == MouseButton::Middle,
                None => false,
            };

            if ends {
                mode.set(None);
                window.refresh();
            }
        }
    });

    // Turning the wheel takes over from autoscroll.
    window.on_mouse_event(move |_: &ScrollEvent, _, window, _| {
        if matches!(mode.get(), Some(Mode::Auto { .. })) {
            mode.set(None);
            window.refresh();
        }
    });
}

#[cfg(test)]
mod tests {
    // `super::*` brings in gpui's `test`, which expands to a bare `#[test]`.
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn autoscroll_speeds_up_away_from_the_origin() {
        assert_eq!(speed(0.), 0.);
        assert_eq!(speed(-DEAD_ZONE), 0.);
        assert_eq!(speed(DEAD_ZONE + 10.), 80.);
        assert_eq!(speed(-DEAD_ZONE - 10.), -80.);
    }
}
