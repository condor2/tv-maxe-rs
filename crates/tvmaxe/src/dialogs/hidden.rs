//! The Hidden channels window: brings hidden channels back in the list.

use super::recordings::close_on_escape;
use crate::window::MainWindow;
use gtk::glib;
use gtk::prelude::*;
use std::rc::Rc;
use tvmaxe_core::i18n::tr;
use tvmaxe_core::{HiddenChannel, Kind};

pub fn hidden_channels(main: &Rc<MainWindow>) {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("boxed-list");
    let empty = gtk::Label::builder()
        .label(tr(
            "No hidden channels.\n\nTo hide one, right-click it in the list → Hide channel.",
        ))
        .justify(gtk::Justification::Center)
        .wrap(true)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();
    empty.add_css_class("dim-label");
    list.set_placeholder(Some(&empty));
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .has_frame(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();

    let all = gtk::Button::with_label(tr("Show all again"));
    let close = gtk::Button::with_label(tr("Close"));
    let footer = gtk::Box::builder().spacing(6).build();
    footer.append(&all);
    footer.append(&gtk::Box::builder().hexpand(true).build());
    footer.append(&close);
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&scrolled);
    content.append(&footer);
    let window = gtk::Window::builder()
        .title(tr("Hidden channels"))
        .transient_for(&main.window)
        .modal(true)
        .default_width(460)
        .default_height(420)
        .child(&content)
        .build();

    let hidden = main.db.borrow().hidden_channels().unwrap_or_default();
    all.set_sensitive(!hidden.is_empty());
    for channel in hidden {
        list.append(&row(main, &list, &all, channel));
    }

    let (m, l) = (Rc::downgrade(main), list.downgrade());
    all.connect_clicked(move |b| {
        if let (Some(m), Some(l)) = (m.upgrade(), l.upgrade()) {
            m.unhide_all_channels();
            l.remove_all();
            b.set_sensitive(false);
        }
    });
    let w = window.downgrade();
    close.connect_clicked(move |_| {
        if let Some(w) = w.upgrade() {
            w.close();
        }
    });
    close_on_escape(&window);
    window.present();
}

fn row(
    main: &Rc<MainWindow>,
    list: &gtk::ListBox,
    all: &gtk::Button,
    channel: HiddenChannel,
) -> gtk::ListBoxRow {
    let name = gtk::Label::builder()
        .label(&channel.name)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    name.add_css_class("channel-title");
    let kind = match channel.kind {
        Kind::Tv => tr("TV"),
        Kind::Radio => tr("Radio"),
    };
    let detail = gtk::Label::builder()
        .label(if channel.list.is_empty() {
            kind.to_string()
        } else {
            format!("{kind} · {}", channel.list)
        })
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    detail.add_css_class("dim-label");
    detail.add_css_class("caption");
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .hexpand(true)
        .spacing(2)
        .build();
    text.append(&name);
    text.append(&detail);
    let show = gtk::Button::builder()
        .label(tr("Show again"))
        .valign(gtk::Align::Center)
        .build();
    let content = gtk::Box::builder()
        .spacing(10)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(10)
        .margin_end(8)
        .build();
    content.append(&text);
    content.append(&show);
    let row = gtk::ListBoxRow::builder()
        .activatable(false)
        .child(&content)
        .build();

    show.connect_clicked(glib::clone!(
        #[weak]
        main,
        #[weak]
        list,
        #[weak]
        all,
        #[weak]
        row,
        move |_| {
            main.unhide_channel(&channel);
            list.remove(&row);
            all.set_sensitive(list.row_at_index(0).is_some());
        }
    ));
    row
}
