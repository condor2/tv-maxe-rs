//! TV-Maxe: the GTK 4 application. The binary (`main.rs`) only calls [`run`]; the rest
//! is a library so the integration tests (`tests/`) can build the window and
//! the player.

mod channel_list;
mod dialogs;
pub mod export;
mod logo;
mod mpris;
pub mod player;
mod settings;
pub mod sleep;
mod window;

use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use tvmaxe_core::i18n::tr;
pub use window::MainWindow;

pub const APP_ID: &str = "io.condor2.TvMaxe";

thread_local! {
    static WINDOW: RefCell<Option<Rc<MainWindow>>> = const { RefCell::new(None) };
}

/// Starts the application (GTK main loop).
pub fn run() -> glib::ExitCode {
    settings::apply_language(&db_path());
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();

    app.connect_startup(setup_app);

    app.connect_activate(|app| {
        if let Some(w) = window(app) {
            w.window.present();
        }
    });

    // `tvmaxe list.db`, `tvmaxe list.m3u` or `tvmaxe https://…` → new subscription.
    app.connect_open(|app, files, _| {
        let Some(w) = window(app) else { return };
        for f in files {
            let src = match f.uri_scheme().as_deref() {
                Some("http" | "https") => f.uri().to_string(),
                _ => f
                    .path()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            };
            w.add_subscription(&src);
        }
        w.window.present();
    });

    app.run()
}

/// Menu, application actions, shortcuts and style. Runs on `startup`;
/// public for the integration tests, which build the application themselves.
#[doc(hidden)]
pub fn setup_app(app: &gtk::Application) {
    app.set_menubar(Some(&menu_bar()));
    let quit = gio::SimpleAction::new("quit", None);
    let a = app.downgrade();
    quit.connect_activate(move |_, _| {
        if let Some(app) = a.upgrade() {
            // Goes through close-request, so the settings are saved.
            app.windows().iter().for_each(|w| w.close());
        }
    });
    app.add_action(&quit);
    for (action, keys) in [
        ("app.quit", &["<Ctrl>q"][..]),
        ("win.subscriptions", &["<Ctrl>b"]),
        ("win.refresh", &["<Ctrl>r", "F5"]),
        ("win.add-channel", &["<Ctrl>n"]),
        ("win.preferences", &["<Ctrl>comma"]),
        ("win.recordings", &["<Ctrl>j"]),
        ("win.record", &["<Ctrl><Shift>r"]),
        ("win.sleep-timer", &["<Ctrl>t"]),
        ("win.favourite-current", &["<Ctrl>d"]),
        ("win.search", &["<Ctrl>f"]),
        ("win.fullscreen", &["F11"]),
        ("win.show-list", &["F9"]),
    ] {
        app.set_accels_for_action(action, keys);
    }
    load_css();
}

fn db_path() -> PathBuf {
    glib::user_data_dir().join("tvmaxe").join("tvmaxe.db")
}

fn window(app: &gtk::Application) -> Option<Rc<MainWindow>> {
    if let Some(w) = WINDOW.with_borrow(|w| w.clone()) {
        return Some(w);
    }
    match MainWindow::new(app, db_path()) {
        Ok(w) => {
            w.start_mpris();
            WINDOW.with_borrow_mut(|slot| *slot = Some(w.clone()));
            Some(w)
        }
        Err(e) => {
            eprintln!("TV-Maxe cannot start: {e:#}");
            show_startup_error(app, &format!("{e:#}"));
            None
        }
    }
}

/// Started from the menu, the application has no terminal: the error must be shown in a window.
fn show_startup_error(app: &gtk::Application, detail: &str) {
    let guard = app.hold();
    let app = app.clone();
    let dialog = gtk::AlertDialog::builder()
        .message(tr("TV-Maxe cannot start"))
        .detail(detail)
        .buttons([tr("Close")])
        .build();
    glib::spawn_future_local(async move {
        let _ = dialog.choose_future(None::<&gtk::Window>).await;
        drop(guard);
        app.quit();
    });
}

fn menu_bar() -> gio::Menu {
    let section = |items: &[(&str, &str)]| {
        let section = gio::Menu::new();
        for (label, action) in items {
            section.append(Some(label), Some(action));
        }
        section
    };
    let menu = |sections: &[gio::Menu]| {
        let menu = gio::Menu::new();
        for section in sections {
            menu.append_section(None, section);
        }
        menu
    };

    // Handled by the window's key controller (they must not steal keys from
    // text fields), so the keys are only shown here.
    let zap = gio::Menu::new();
    let audio = gio::Menu::new();
    for (section, label, action, accel) in [
        (&zap, tr("Next channel"), "win.zap-next", "Page_Down"),
        (&zap, tr("Previous channel"), "win.zap-prev", "Page_Up"),
        (
            &zap,
            tr("Last channel watched"),
            "win.zap-back",
            "BackSpace",
        ),
        (&audio, tr("Next audio track"), "win.cycle-audio", "a"),
        (&audio, tr("Mute"), "win.mute", "m"),
    ] {
        let item = gio::MenuItem::new(Some(label), Some(action));
        item.set_attribute_value("accel", Some(&accel.to_variant()));
        section.append_item(&item);
    }
    audio.append_submenu(Some(tr("Aspect ratio")), &window::picture::aspect_menu());

    let file = menu(&[
        section(&[(tr("Save local list…"), "win.export-local")]),
        section(&[(tr("Quit"), "app.quit")]),
    ]);
    let channels = menu(&[
        section(&[
            (tr("Add channel…"), "win.add-channel"),
            (
                tr("Add to / remove from favourites"),
                "win.favourite-current",
            ),
            (tr("Hidden channels…"), "win.hidden-channels"),
        ]),
        section(&[
            (tr("Subscriptions…"), "win.subscriptions"),
            (tr("Xtream Codes account…"), "win.add-xtream"),
            (tr("Update lists"), "win.refresh"),
        ]),
    ]);
    let playback = menu(&[
        section(&[
            (tr("Play / Pause"), "win.play-pause"),
            (tr("Stop"), "win.stop"),
        ]),
        zap,
        audio,
        section(&[(tr("Record channel"), "win.record")]),
    ]);
    let tools = menu(&[
        section(&[
            (tr("Recordings…"), "win.recordings"),
            (tr("Sleep timer…"), "win.sleep-timer"),
        ]),
        section(&[(tr("Preferences…"), "win.preferences")]),
    ]);
    let view = menu(&[
        section(&[
            (tr("Fullscreen"), "win.fullscreen"),
            (tr("Channel list"), "win.show-list"),
        ]),
        section(&[
            (tr("Show favourites"), "win.show-favourites"),
            (tr("Search channel"), "win.search"),
        ]),
    ]);
    let help = menu(&[section(&[(tr("About TV-Maxe"), "win.about")])]);

    let bar = gio::Menu::new();
    for (label, submenu) in [
        (tr("_File"), file),
        (tr("_Channels"), channels),
        (tr("_Playback"), playback),
        (tr("_Tools"), tools),
        (tr("_View"), view),
        (tr("_Help"), help),
    ] {
        bar.append_submenu(Some(label), &submenu);
    }
    bar
}

fn load_css() {
    let css = gtk::CssProvider::new();
    css.load_from_string(
        ".video-area { background: black; }
         .video-placeholder { background: black; }
         .video-placeholder label { color: #d0d0d0; font-size: 1.4em; }
         .video-placeholder image { color: #6a6a6a; }
         .channel-title { font-weight: bold; }
         .recording-indicator { color: #e01b24; font-weight: bold; }
         .recording-active { color: #e01b24; }
         .favourite-star { color: #e5a50a; }
         .epg-next { padding: 0 4px; margin-left: -4px; min-height: 0; font-weight: normal; }
         .epg-progress progress, .epg-progress trough { min-height: 4px; }
         .zap-osd { font-size: 1.6em; font-weight: bold; padding: 6px 14px; border-radius: 8px; }",
    );
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().expect("display"),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}
