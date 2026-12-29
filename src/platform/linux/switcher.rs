//! The windows that are open, through `wlr-foreign-toplevel-management`,
//! which is what taskbars use.
//!
//! Each call is a connection of its own, over in a millisecond. One that
//! stayed would hear of every title that changes, all day.

use std::sync::Arc;

use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry::WlRegistry, wl_seat::WlSeat};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop, event_created_child,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self, State, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
};

use crate::plugins::windows::Open;

struct Toplevel {
    handle: ZwlrForeignToplevelHandleV1,
    title: String,
    /// The name of its `.desktop` file, mostly.
    app_id: String,
    active: bool,
}

impl Toplevel {
    fn id(&self, index: usize) -> String {
        format!("{index} {}", self.app_id)
    }
}

#[derive(Default)]
struct Toplevels(Vec<Toplevel>);

struct Session {
    windows: Vec<Toplevel>,
    globals: GlobalList,
    queue: EventQueue<Toplevels>,
}

/// Every window, in the order they were opened.
fn session() -> Option<Session> {
    let conn = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<Toplevels>(&conn).ok()?;
    let qh = queue.handle();
    let _: ZwlrForeignToplevelManagerV1 = globals.bind(&qh, 1..=3, ()).ok()?;
    let mut windows = Toplevels::default();
    // The first brings the windows, the second what they are called.
    for _ in 0..2 {
        queue.roundtrip(&mut windows).ok()?;
    }
    Some(Session {
        windows: windows.0,
        globals,
        queue,
    })
}

/// The windows that are open, the one in use last: it is the one to leave.
pub fn list() -> Vec<Open> {
    let Some(session) = session() else {
        crate::dlog!("switcher: this compositor does not say what windows there are");
        return Vec::new();
    };
    let apps = crate::appindex::load().map_or(Vec::new(), |index| index.apps);
    let mut windows: Vec<_> = session.windows.iter().enumerate().collect();
    windows.sort_by_key(|(_, w)| w.active);
    windows
        .into_iter()
        .map(|(i, w)| {
            let app = apps.iter().find(|app| {
                let name = app.app_id.strip_suffix(".desktop");
                name.is_some_and(|name| name.eq_ignore_ascii_case(&w.app_id))
            });
            Open {
                id: w.id(i).into(),
                title: w.title.as_str().into(),
                app: app.map_or(Arc::from(&*w.app_id), |app| app.name.clone()),
                icon: app.and_then(|app| app.icon.clone()),
            }
        })
        .collect()
}

/// Bring the window with this id to the front. False when it is gone.
pub fn focus(id: &str) -> bool {
    let focus = || {
        let mut session = session()?;
        let mut windows = session.windows.iter().enumerate();
        let (_, window) = windows.find(|(i, w)| w.id(*i) == id)?;
        let seat: WlSeat = session
            .globals
            .bind(&session.queue.handle(), 1..=1, ())
            .ok()?;
        window.handle.activate(&seat);
        session.queue.roundtrip(&mut Toplevels::default()).ok()
    };
    focus().is_some()
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for Toplevels {
    fn event(
        windows: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } = event {
            windows.0.push(Toplevel {
                handle: toplevel,
                title: String::new(),
                app_id: String::new(),
                active: false,
            });
        }
    }

    event_created_child!(Toplevels, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for Toplevels {
    fn event(
        windows: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Event;
        let Some(at) = windows.0.iter().position(|w| w.handle == *handle) else {
            return;
        };
        let window = &mut windows.0[at];
        match event {
            Event::Title { title } => window.title = title,
            Event::AppId { app_id } => window.app_id = app_id,
            // An array of numbers, as the protocol has it.
            Event::State { state } => {
                let active = (State::Activated as u32).to_ne_bytes();
                window.active = state.as_chunks().0.contains(&active);
            }
            Event::Closed => {
                windows.0.remove(at);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Toplevels {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Toplevels: ignore WlSeat);
