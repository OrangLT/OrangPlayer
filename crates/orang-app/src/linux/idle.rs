use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry::WlRegistry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
};

struct State;

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(State: ZwpIdleInhibitManagerV1);
delegate_noop!(State: ZwpIdleInhibitorV1);

pub struct Idle {
    conn: Connection,
    queue: EventQueue<State>,
    manager: ZwpIdleInhibitManagerV1,
    surface: WlSurface,
    held: Option<ZwpIdleInhibitorV1>,
}

impl Idle {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawDisplayHandle::Wayland(d) = cc.display_handle().ok()?.as_raw() else { return None };
        let RawWindowHandle::Wayland(w) = cc.window_handle().ok()?.as_raw() else { return None };
        // SAFETY: both pointers belong to the window, on_exit drops this first
        let (conn, id) = unsafe {
            let conn = Connection::from_backend(Backend::from_foreign_display(d.display.as_ptr().cast()));
            (conn, ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr().cast()).ok()?)
        };
        let surface = WlSurface::from_id(&conn, id).ok()?;
        let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
        let manager = globals.bind(&queue.handle(), 1..=1, ()).ok()?;
        Some(Self { conn, queue, manager, surface, held: None })
    }

    pub fn hold(&mut self, on: bool) {
        if on == self.held.is_some() {
            return;
        }
        match self.held.take() {
            Some(h) => h.destroy(),
            None => self.held = Some(self.manager.create_inhibitor(&self.surface, &self.queue.handle(), ())),
        }
        let _ = self.conn.flush();
    }
}
