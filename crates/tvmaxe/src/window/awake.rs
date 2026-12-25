//! Keeps the screen on and the computer awake during playback.
//!
//! No single interface works on every desktop, so all of them are asked; the
//! ones that do not exist are ignored:
//!
//! - GTK: GNOME's session manager, the desktop portal and Wayland compositors;
//! - `org.freedesktop.ScreenSaver`: KDE Plasma and others;
//! - `org.freedesktop.PowerManagement`: Xfce, where it covers both the power
//!   manager and the screensaver.
//!
//! If TV-Maxe crashes, the services drop its requests by themselves.

use super::MainWindow;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use tvmaxe_core::Kind;
use tvmaxe_core::i18n::tr;

/// What playback needs from the desktop.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Need {
    /// TV: the screen stays on.
    Screen,
    /// Radio: the screen may turn off, but the computer must not suspend.
    Computer,
}

/// A D-Bus service with the freedesktop `Inhibit`/`UnInhibit` methods.
struct Service {
    name: &'static str,
    path: &'static str,
    interface: &'static str,
}

const SERVICES: [Service; 2] = [
    Service {
        name: "org.freedesktop.ScreenSaver",
        path: "/org/freedesktop/ScreenSaver",
        interface: "org.freedesktop.ScreenSaver",
    },
    Service {
        name: "org.freedesktop.PowerManagement",
        path: "/org/freedesktop/PowerManagement/Inhibit",
        interface: "org.freedesktop.PowerManagement.Inhibit",
    },
];

impl Service {
    async fn call(&self, method: &str, args: glib::Variant) -> Result<glib::Variant, glib::Error> {
        let bus = gio::bus_get_future(gio::BusType::Session).await?;
        bus.call_future(
            Some(self.name),
            self.path,
            self.interface,
            method,
            Some(&args),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            5_000,
        )
        .await
    }

    async fn release(&self, cookie: u32) {
        let _ = self.call("UnInhibit", (cookie,).to_variant()).await;
    }
}

/// The requests in force; dropping it withdraws them.
struct Inhibition {
    need: Need,
    app: gtk::Application,
    gtk_cookie: u32,
    /// The answers of the D-Bus services received so far.
    cookies: Rc<RefCell<Vec<(&'static Service, u32)>>>,
    released: Rc<Cell<bool>>,
}

impl Inhibition {
    fn new(app: &gtk::Application, window: &gtk::ApplicationWindow, need: Need) -> Self {
        let reason = tr("Playing a channel");
        let flags = match need {
            // Not together with SUSPEND: the GTK portal refuses the pair, and a
            // session that is not idle does not suspend by itself anyway.
            Need::Screen => gtk::ApplicationInhibitFlags::IDLE,
            Need::Computer => gtk::ApplicationInhibitFlags::SUSPEND,
        };
        let this = Self {
            need,
            app: app.clone(),
            gtk_cookie: app.inhibit(Some(window), flags, Some(reason)),
            cookies: Rc::default(),
            released: Rc::default(),
        };
        // These services also keep the screen on, which radio does not need.
        if need == Need::Screen {
            for service in &SERVICES {
                let (cookies, released) = (this.cookies.clone(), this.released.clone());
                glib::spawn_future_local(async move {
                    let args = ("TV-Maxe", reason).to_variant();
                    let answer = service.call("Inhibit", args).await;
                    let Some((cookie,)) = answer.ok().and_then(|v| v.get::<(u32,)>()) else {
                        return;
                    };
                    if released.get() {
                        // Playback ended before the answer came.
                        service.release(cookie).await;
                    } else {
                        cookies.borrow_mut().push((service, cookie));
                    }
                });
            }
        }
        this
    }
}

impl Drop for Inhibition {
    fn drop(&mut self) {
        self.released.set(true);
        if self.gtk_cookie != 0 {
            self.app.uninhibit(self.gtk_cookie);
        }
        for (service, cookie) in self.cookies.take() {
            glib::spawn_future_local(service.release(cookie));
        }
    }
}

#[derive(Default)]
pub(super) struct Awake(RefCell<Option<Inhibition>>);

impl MainWindow {
    /// Follows the playback state; cheap to call when nothing changed.
    pub(super) fn update_awake(&self) {
        let playing = self.player.is_active() && !self.player.is_paused();
        let need = self
            .current
            .borrow()
            .as_ref()
            .filter(|_| playing)
            .map(|c| match c.kind {
                Kind::Tv => Need::Screen,
                Kind::Radio => Need::Computer,
            });
        let mut slot = self.awake.0.borrow_mut();
        if slot.as_ref().map(|i| i.need) == need {
            return;
        }
        *slot = None;
        if let (Some(need), Some(app)) = (need, self.window.application()) {
            *slot = Some(Inhibition::new(&app, &self.window, need));
        }
    }
}
