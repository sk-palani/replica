//! Fast in-app preview for identical-files results (SPEC: Space / Preview).

use std::path::Path;

use adw::prelude::*;
use gtk::gio;
use gtk::glib;

use crate::paths::prefer_host_path;
use crate::util::format_bytes;

/// Open a lightweight preview dialog for `path`.
pub fn show_preview(parent: &impl IsA<gtk::Widget>, path: &Path) {
    let path = prefer_host_path(path);
    let dialog = adw::Dialog::builder()
        .title(
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Preview".into()),
        )
        .content_width(780)
        .content_height(560)
        .build();

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    let open_btn = gtk::Button::with_label("Open");
    open_btn.add_css_class("flat");
    open_btn.set_tooltip_text(Some("Open with default app"));
    let path_open = path.clone();
    open_btn.connect_clicked(move |_| {
        let _ = open_externally(&path_open);
    });
    header.pack_start(&open_btn);
    toolbar.add_top_bar(&header);

    let body = build_preview_body(&path);
    toolbar.set_content(Some(&body));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(parent));
}

fn build_preview_body(path: &Path) -> gtk::Widget {
    let file = gio::File::for_path(path);
    let ctype = file
        .query_info(
            "standard::content-type,standard::size,standard::icon",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok();
    let content_type = ctype
        .as_ref()
        .and_then(|i| i.content_type())
        .map(|c| c.to_string())
        .unwrap_or_default();
    let size = ctype.as_ref().map(|i| i.size()).unwrap_or(0).max(0) as u64;

    if content_type.starts_with("image/") {
        return image_preview(path, &content_type, size).upcast();
    }
    if content_type.starts_with("text/")
        || content_type == "application/json"
        || content_type == "application/xml"
        || content_type == "application/javascript"
        || path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "txt" | "md" | "rs" | "toml" | "json" | "csv" | "log" | "svg"
            )
        })
    {
        return text_preview(path, &content_type, size).upcast();
    }

    fallback_preview(
        path,
        &content_type,
        size,
        ctype.as_ref().and_then(|i| i.icon()),
    )
    .upcast()
}

fn image_preview(path: &Path, content_type: &str, size: u64) -> gtk::Box {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let meta = gtk::Label::new(Some(&format!(
        "{} · {}",
        pretty_type(content_type),
        format_bytes(size)
    )));
    meta.add_css_class("dim-label");
    meta.set_halign(gtk::Align::Center);
    meta.set_margin_top(8);

    let picture = gtk::Picture::for_filename(path);
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.set_can_shrink(true);
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    picture.set_margin_start(12);
    picture.set_margin_end(12);
    picture.set_margin_bottom(12);

    col.append(&meta);
    col.append(&picture);
    col
}

fn text_preview(path: &Path, content_type: &str, size: u64) -> gtk::Box {
    const MAX: u64 = 256 * 1024;
    let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let truncated = size > MAX;
    let meta = gtk::Label::new(Some(&format!(
        "{} · {}{}",
        pretty_type(content_type),
        format_bytes(size),
        if truncated {
            " · showing first 256 KB"
        } else {
            ""
        }
    )));
    meta.add_css_class("dim-label");
    meta.set_halign(gtk::Align::Start);
    meta.set_margin_start(12);
    meta.set_margin_top(8);

    let text = read_text_head(path, MAX as usize)
        .unwrap_or_else(|| "Could not read this file as text.".into());
    let buffer = gtk::TextBuffer::new(None::<&gtk::TextTagTable>);
    buffer.set_text(&text);
    let view = gtk::TextView::with_buffer(&buffer);
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_monospace(true);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_left_margin(12);
    view.set_right_margin(12);
    view.set_top_margin(8);
    view.set_bottom_margin(8);

    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hexpand(true);
    scroll.set_child(Some(&view));

    col.append(&meta);
    col.append(&scroll);
    col
}

fn fallback_preview(
    path: &Path,
    content_type: &str,
    size: u64,
    icon: Option<gio::Icon>,
) -> gtk::Box {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 16);
    col.set_valign(gtk::Align::Center);
    col.set_halign(gtk::Align::Center);
    col.set_margin_top(48);
    col.set_margin_bottom(48);
    col.set_margin_start(24);
    col.set_margin_end(24);

    let image = if let Some(icon) = icon {
        gtk::Image::from_gicon(&icon)
    } else {
        gtk::Image::from_icon_name("text-x-generic")
    };
    image.set_pixel_size(96);

    let name = gtk::Label::new(
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .as_deref(),
    );
    name.add_css_class("title-3");
    name.set_wrap(true);
    name.set_justify(gtk::Justification::Center);

    let meta = gtk::Label::new(Some(&format!(
        "{} · {}\n{}",
        pretty_type(content_type),
        format_bytes(size),
        path.display()
    )));
    meta.add_css_class("dim-label");
    meta.set_justify(gtk::Justification::Center);
    meta.set_wrap(true);

    let open = gtk::Button::with_label("Open with Default App");
    open.add_css_class("pill");
    open.add_css_class("suggested-action");
    let path_open = path.to_path_buf();
    open.connect_clicked(move |_| {
        let _ = open_externally(&path_open);
    });

    col.append(&image);
    col.append(&name);
    col.append(&meta);
    col.append(&open);
    col
}

fn read_text_head(path: &Path, max: usize) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let slice = if bytes.len() > max {
        &bytes[..max]
    } else {
        &bytes
    };
    // Lossy is fine for a quick peek at mixed encodings.
    Some(String::from_utf8_lossy(slice).into_owned())
}

fn pretty_type(content_type: &str) -> String {
    if content_type.is_empty() {
        return "File".into();
    }
    let desc = gio::content_type_get_description(content_type);
    if desc.is_empty() {
        content_type.to_string()
    } else {
        desc.to_string()
    }
}

fn open_externally(path: &Path) -> Result<(), glib::Error> {
    let uri = glib::filename_to_uri(path, None)?;
    gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>)
}

/// Reveal `path` in the file manager (selects the file when the DE supports it).
pub fn open_containing_folder(parent: &impl IsA<gtk::Widget>, path: &Path) {
    let path = prefer_host_path(path);
    let file = gio::File::for_path(&path);
    let launcher = gtk::FileLauncher::new(Some(&file));
    let parent = parent.clone().upcast::<gtk::Widget>();
    launcher.open_containing_folder(
        parent.root().and_downcast_ref::<gtk::Window>(),
        None::<gio::Cancellable>.as_ref(),
        move |result| {
            if let Err(e) = result {
                tracing::warn!("open containing folder failed: {e}");
            }
        },
    );
}
