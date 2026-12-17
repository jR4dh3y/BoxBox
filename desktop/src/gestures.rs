//! Touchpad pinches for Quick Look: two fingers spreading zoom, and turning
//! rotates. GPUI 0.2 delivers no gestures, so on Wayland this joins GPUI's own
//! connection with a second event queue, as `drag_out/wayland.rs` does, and
//! asks for `zwp_pointer_gestures_v1` pinches on a pointer of its own. Its
//! events are read on a thread and sent to whoever listens on the window the
//! pinch is over.
//!
//! X11 has pinches only in XInput 2.4, which GPUI does not select, and on
//! Windows a touchpad pinch arrives as Ctrl and the wheel, which Quick Look
//! already zooms with; so both get nothing here.

/// One step of a pinch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pinch {
    Begin,
    /// How much the fingers spread since the last step, as a factor, and
    /// turned, in degrees clockwise.
    Update { scale: f32, rotation: f32 },
    End,
}

/// Pinches over `window`, or `None` where they are not available.
#[cfg(target_os = "linux")]
pub(crate) fn listen(window: &gpui::Window) -> Option<async_channel::Receiver<Pinch>> {
    // GPUI's test windows have no platform window to ask.
    if cfg!(test) {
        return None;
    }
    wayland::listen(window)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn listen(_: &gpui::Window) -> Option<async_channel::Receiver<Pinch>> {
    None
}

#[cfg(target_os = "linux")]
mod wayland {
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread;

    use anyhow::{bail, Result};
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use wayland_backend::client::Backend;
    use wayland_client::globals::{registry_queue_init, GlobalListContents};
    use wayland_client::protocol::wl_pointer::{self, WlPointer};
    use wayland_client::protocol::wl_registry::WlRegistry;
    use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
    use wayland_client::protocol::wl_surface::WlSurface;
    use wayland_client::{delegate_noop, Connection, Dispatch, Proxy, QueueHandle, WEnum};
    use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::{self, ZwpPointerGesturePinchV1};
    use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::ZwpPointerGesturesV1;

    use super::Pinch;

    /// A listener: the `wl_surface` of its window, as an address, and where to send.
    type Listener = (usize, async_channel::Sender<Pinch>);

    #[derive(Default)]
    struct Shared {
        listeners: Mutex<Vec<Listener>>,
    }

    /// Started once, on the first window that listens; `None` when it could not be.
    static SHARED: OnceLock<Option<Arc<Shared>>> = OnceLock::new();

    pub(super) fn listen(window: &gpui::Window) -> Option<async_channel::Receiver<Pinch>> {
        let Ok(RawWindowHandle::Wayland(surface)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) else { return None };
        let shared = SHARED.get_or_init(|| match connect(window) {
            Ok(shared) => Some(shared),
            Err(error) => {
                log::info!("touchpad pinches are unavailable: {error:#}");
                None
            }
        });
        let shared = shared.as_ref()?;
        let (sender, receiver) = async_channel::unbounded();
        let mut listeners = shared.listeners.lock().ok()?;
        listeners.retain(|(_, sender)| !sender.is_closed());
        listeners.push((surface.surface.as_ptr() as usize, sender));
        Some(receiver)
    }

    fn connect(window: &gpui::Window) -> Result<Arc<Shared>> {
        let Ok(RawDisplayHandle::Wayland(display)) = window.display_handle().map(|handle| handle.as_raw()) else {
            bail!("the window is not on Wayland");
        };
        // Safety: GPUI keeps this `wl_display` open until the app quits, and the
        // event thread only sleeps in `poll` after that.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let shared = Arc::new(Shared::default());
        let thread_shared = shared.clone();
        // The registry is read on the thread too: reading GPUI's connection on
        // the UI thread would take events GPUI's own loop then misses.
        thread::Builder::new().name("wayland-pinch".into()).spawn(move || {
            if let Err(error) = run(&conn, thread_shared) {
                log::info!("touchpad pinches are unavailable: {error:#}");
            }
        })?;
        Ok(shared)
    }

    fn run(conn: &Connection, shared: Arc<Shared>) -> Result<()> {
        let (globals, mut queue) = registry_queue_init::<State>(conn)?;
        let handle = queue.handle();
        let gestures: ZwpPointerGesturesV1 = globals.bind(&handle, 1..=1, ()).map_err(|_| anyhow::anyhow!("the compositor has no pointer gestures"))?;
        let _seat: WlSeat = globals.bind(&handle, 1..=5, ())?;
        let mut state = State { shared, gestures, pointer: None, pinch: None, surface: None, scale: 1. };
        loop {
            queue.blocking_dispatch(&mut state)?;
        }
    }

    struct State {
        shared: Arc<Shared>,
        gestures: ZwpPointerGesturesV1,
        pointer: Option<WlPointer>,
        pinch: Option<ZwpPointerGesturePinchV1>,
        /// The surface the pinch in progress began over.
        surface: Option<usize>,
        /// The pinch's scale at its last step; the compositor's is since it began.
        scale: f64,
    }

    impl State {
        fn send(&self, pinch: Pinch) {
            let Some(surface) = self.surface else { return };
            if let Ok(listeners) = self.shared.listeners.lock() {
                for (_, sender) in listeners.iter().filter(|(listening, _)| *listening == surface) {
                    let _ = sender.try_send(pinch);
                }
            }
        }
    }

    impl Dispatch<WlSeat, ()> for State {
        fn event(state: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, handle: &QueueHandle<Self>) {
            let wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) } = event else { return };
            let has_pointer = capabilities.contains(Capability::Pointer);
            if has_pointer && state.pointer.is_none() {
                let pointer = seat.get_pointer(handle, ());
                state.pinch = Some(state.gestures.get_pinch_gesture(&pointer, handle, ()));
                state.pointer = Some(pointer);
            } else if !has_pointer {
                if let Some(pinch) = state.pinch.take() {
                    pinch.destroy();
                }
                if let Some(pointer) = state.pointer.take() {
                    if pointer.version() >= 3 {
                        pointer.release();
                    }
                }
            }
        }
    }

    impl Dispatch<ZwpPointerGesturePinchV1, ()> for State {
        fn event(state: &mut Self, _: &ZwpPointerGesturePinchV1, event: zwp_pointer_gesture_pinch_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            match event {
                zwp_pointer_gesture_pinch_v1::Event::Begin { surface, .. } => {
                    state.surface = Some(surface.id().as_ptr() as usize);
                    state.scale = 1.;
                    state.send(Pinch::Begin);
                }
                zwp_pointer_gesture_pinch_v1::Event::Update { scale, rotation, .. } => {
                    let step = if state.scale > 0. { scale / state.scale } else { 1. };
                    state.scale = scale;
                    state.send(Pinch::Update { scale: step as f32, rotation: rotation as f32 });
                }
                zwp_pointer_gesture_pinch_v1::Event::End { .. } => {
                    state.send(Pinch::End);
                    state.surface = None;
                }
                _ => {}
            }
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for State {
        fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }

    // This pointer's own motion and buttons are GPUI's to answer.
    impl Dispatch<WlPointer, ()> for State {
        fn event(_: &mut Self, _: &WlPointer, _: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }

    delegate_noop!(State: ignore ZwpPointerGesturesV1);
    delegate_noop!(State: ignore WlSurface);
}
