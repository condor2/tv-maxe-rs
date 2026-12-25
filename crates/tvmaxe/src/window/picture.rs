//! Mute, the aspect ratio of the picture and the menu of the video area.

use super::MainWindow;
use crate::player::Aspect;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::rc::Rc;
use tvmaxe_core::Kind;
use tvmaxe_core::i18n::{fill, tr};

/// Icons of the volume button: muted, loudest, then the levels in between.
pub(super) const VOLUME_ICONS: [&str; 4] = [
    "audio-volume-muted-symbolic",
    "audio-volume-high-symbolic",
    "audio-volume-low-symbolic",
    "audio-volume-medium-symbolic",
];

impl MainWindow {
    pub(super) fn install_picture_actions(self: &Rc<Self>) {
        let mute = gio::SimpleAction::new_stateful("mute", None, &false.to_variant());
        let w = Rc::downgrade(self);
        mute.connect_activate(move |_, _| {
            if let Some(w) = w.upgrade() {
                w.toggle_mute();
            }
        });
        self.window.add_action(&mute);

        // Radio items: the state is the ratio in use.
        let aspect = gio::SimpleAction::new_stateful(
            "aspect",
            Some(glib::VariantTy::STRING),
            &Aspect::Auto.as_str().to_variant(),
        );
        aspect.set_enabled(false);
        let w = Rc::downgrade(self);
        aspect.connect_activate(move |_, p| {
            if let (Some(w), Some(aspect)) =
                (w.upgrade(), p.and_then(|p| p.str()).and_then(Aspect::parse))
            {
                w.choose_aspect(aspect);
            }
        });
        self.window.add_action(&aspect);

        let click = gtk::GestureClick::builder().button(3).build();
        let w = Rc::downgrade(self);
        click.connect_pressed(move |g, _, x, y| {
            // Anchored to the overlay around the video, which has the same
            // coordinates: on the GLArea itself the menu is cut short.
            if let (Some(w), Some(area)) = (w.upgrade(), g.widget().and_then(|a| a.parent())) {
                g.set_state(gtk::EventSequenceState::Claimed);
                popup_menu(&w.video_menu(), &area, x, y);
            }
        });
        self.player.widget().add_controller(click);
    }

    fn stateful(&self, name: &str) -> Option<gio::SimpleAction> {
        self.window.lookup_action(name).and_downcast()
    }

    // ---------- Mute ----------

    pub fn is_muted(&self) -> bool {
        self.stateful("mute")
            .and_then(|a| a.state())
            .and_then(|s| s.get())
            .unwrap_or(false)
    }

    /// M key: sound off / on, with the result shown over the video.
    pub fn toggle_mute(&self) {
        let muted = !self.is_muted();
        self.set_muted(muted);
        self.show_osd(if muted {
            tr("Sound off")
        } else {
            tr("Sound on")
        });
    }

    pub(super) fn set_muted(&self, muted: bool) {
        self.player.set_muted(muted);
        // Muted: the same icon at every level.
        let icons: &[&str] = if muted {
            &VOLUME_ICONS[..1]
        } else {
            &VOLUME_ICONS
        };
        self.volume.set_icons(icons);
        if let Some(a) = self.stateful("mute") {
            a.set_state(&muted.to_variant());
        }
    }

    // ---------- Aspect ratio ----------

    /// Applies the ratio remembered for the current channel.
    pub(super) fn restore_aspect(&self) {
        let cur = self.current.borrow();
        let tv = cur.as_ref().filter(|c| c.kind == Kind::Tv);
        let aspect = tv
            .filter(|c| c.channel_id >= 0)
            .and_then(|c| self.db.borrow().channel_aspect(c.urls.first()?))
            .and_then(|s| Aspect::parse(&s))
            .unwrap_or_default();
        self.apply_aspect(aspect);
        if let Some(a) = self.stateful("aspect") {
            a.set_enabled(tv.is_some());
        }
    }

    fn apply_aspect(&self, aspect: Aspect) {
        self.player.set_aspect(aspect);
        if let Some(a) = self.stateful("aspect") {
            a.set_state(&aspect.as_str().to_variant());
        }
    }

    /// Chosen in the menu: remembered for this channel (not for recordings).
    fn choose_aspect(&self, aspect: Aspect) {
        self.apply_aspect(aspect);
        self.show_osd(&fill(tr("Aspect ratio: %1"), &[&aspect.label()]));
        let cur = self.current.borrow();
        if let Some(url) = cur
            .as_ref()
            .filter(|c| c.channel_id >= 0)
            .and_then(|c| c.urls.first())
        {
            let value = (aspect != Aspect::Auto).then(|| aspect.as_str());
            let saved = self.db.borrow().set_channel_aspect(url, value);
            if let Err(e) = saved {
                self.set_status(&e.to_string());
            }
        }
    }

    // ---------- Menu ----------

    /// What `win.record` does now.
    pub(super) fn record_label(&self) -> &'static str {
        if self.current_manual_recording().is_some() {
            tr("Stop recording")
        } else {
            tr("Record channel")
        }
    }

    /// The menu shown by a right click on the video.
    #[doc(hidden)]
    pub fn video_menu(&self) -> gio::Menu {
        let menu = gio::Menu::new();
        let playback = gio::Menu::new();
        playback.append(Some(tr("Play / Pause")), Some("win.play-pause"));
        playback.append(Some(tr("Stop")), Some("win.stop"));
        menu.append_section(None, &playback);

        let view = gio::Menu::new();
        view.append(Some(tr("Mute")), Some("win.mute"));
        view.append(Some(tr("Fullscreen")), Some("win.fullscreen"));
        menu.append_section(None, &view);

        let tracks = self.audio_menu();
        if tracks.n_items() > 1 {
            menu.append_section(Some(tr("Audio track")), &tracks);
        }
        let kind = self.current.borrow().as_ref().map(|c| c.kind);
        if kind == Some(Kind::Tv) {
            menu.append_section(Some(tr("Aspect ratio")), &aspect_menu());
        }
        if kind.is_some() {
            let record = gio::Menu::new();
            record.append(Some(self.record_label()), Some("win.record"));
            menu.append_section(None, &record);
        }
        menu
    }
}

pub(crate) fn aspect_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for aspect in Aspect::ALL {
        let item = gio::MenuItem::new(Some(aspect.label()), None);
        item.set_action_and_target_value(Some("win.aspect"), Some(&aspect.as_str().to_variant()));
        menu.append_item(&item);
    }
    menu
}

/// Changes the label of the entry that runs `action`, wherever it is in `menu`.
/// Entries of a `GMenu` cannot be modified, so it is replaced.
pub(super) fn relabel(menu: &gio::MenuModel, action: &str, label: &str) {
    for i in 0..menu.n_items() {
        for link in ["section", "submenu"] {
            if let Some(m) = menu.item_link(i, link) {
                relabel(&m, action, label);
            }
        }
        let text = |name| {
            menu.item_attribute_value(i, name, None)
                .and_then(|v| v.get::<String>())
        };
        if text("action").as_deref() == Some(action)
            && text("label").as_deref() != Some(label)
            && let Some(menu) = menu.downcast_ref::<gio::Menu>()
        {
            menu.remove(i);
            menu.insert(i, Some(label), Some(action));
        }
    }
}

/// Opens a context menu at a point of `anchor`.
pub(super) fn popup_menu(menu: &gio::Menu, anchor: &gtk::Widget, x: f64, y: f64) {
    let pop = gtk::PopoverMenu::from_model(Some(menu));
    pop.set_parent(anchor);
    pop.set_has_arrow(false);
    pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
}
