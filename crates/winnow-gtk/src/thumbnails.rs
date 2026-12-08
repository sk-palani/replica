//! Scaled image loaders for Similar results (SPEC: lazy thumbs, no full-res tiles).

use std::path::Path;

use gtk::gdk;
use gtk::gdk::prelude::TextureExt;
use gtk::gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
use gtk::gio;
use gtk::gio::prelude::FileExtManual;
use gtk::glib;

use crate::paths::prefer_host_path;

/// Tile size used in the similar-images FlowBox (matches design cards ~166×148).
pub const TILE_W: i32 = 168;
pub const TILE_H: i32 = 126;

/// Larger paintables for the Compare view.
pub const COMPARE_MAX: i32 = 1400;

/// Build a `Picture` from a downscaled pixbuf (never feeds full-res into GTK).
pub fn picture_scaled(path: &Path, max_w: i32, max_h: i32) -> gtk::Picture {
    let picture = gtk::Picture::new();
    picture.set_can_shrink(true);
    set_picture_scaled(&picture, path, max_w, max_h);
    picture
}

/// Load a scaled texture into an existing `Picture`, with GIO fallback.
pub fn set_picture_scaled(picture: &gtk::Picture, path: &Path, max_w: i32, max_h: i32) {
    if let Some(tex) = texture_scaled(path, max_w, max_h) {
        picture.set_paintable(Some(&tex));
        return;
    }
    // Prefer host path, then original — Flatpak may only see one of them.
    let host = prefer_host_path(path);
    let fallback = if host.exists() {
        host
    } else {
        path.to_path_buf()
    };
    picture.set_file(Some(&gio::File::for_path(fallback)));
}

pub fn texture_scaled(path: &Path, max_w: i32, max_h: i32) -> Option<gdk::Texture> {
    pixbuf_scaled(path, max_w.max(max_h)).map(|pb| gdk::Texture::for_pixbuf(&pb))
}

/// Scaled pixbuf for DrawingArea compare wipe (and texture conversion).
///
/// DECISION: Prefer `gdk::Texture::from_filename` then download to Pixbuf.
/// Direct `Pixbuf::from_file*` goes through glycin sandboxed loaders that often
/// fail inside the Flatpak SDK, while Texture loads reliably (and Picture already
/// used a GIO fallback for tiles).
pub fn pixbuf_scaled(path: &Path, max_edge: i32) -> Option<Pixbuf> {
    let host = prefer_host_path(path);
    for candidate in [host.as_path(), path] {
        if let Some(pb) = pixbuf_via_texture(candidate, max_edge) {
            return Some(pb);
        }
        if let Ok(pixbuf) = Pixbuf::from_file_at_scale(candidate, max_edge, max_edge, true) {
            return Some(pixbuf);
        }
        if let Ok(pixbuf) = Pixbuf::from_file(candidate) {
            return Some(scale_pixbuf_to_max(pixbuf, max_edge));
        }
        // Last resort: GIO bytes → Texture → Pixbuf (portal paths).
        let file = gio::File::for_path(candidate);
        if let Ok((bytes, _)) = file.load_contents(gio::Cancellable::NONE) {
            if let Ok(tex) = gdk::Texture::from_bytes(&glib::Bytes::from(bytes.as_ref())) {
                if let Some(pb) = pixbuf_from_texture(&tex) {
                    return Some(scale_pixbuf_to_max(pb, max_edge));
                }
            }
        }
    }
    None
}

fn pixbuf_via_texture(path: &Path, max_edge: i32) -> Option<Pixbuf> {
    let tex = gdk::Texture::from_filename(path).ok()?;
    let pb = pixbuf_from_texture(&tex)?;
    Some(scale_pixbuf_to_max(pb, max_edge))
}

fn pixbuf_from_texture(tex: &gdk::Texture) -> Option<Pixbuf> {
    let w = tex.width();
    let h = tex.height();
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut downloader = gdk::TextureDownloader::new(tex);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = downloader.download_bytes();
    // SAFETY: TextureDownloader guarantees R8G8B8A8 with the given stride.
    Some(Pixbuf::from_bytes(
        &glib::Bytes::from(bytes.as_ref()),
        Colorspace::Rgb,
        true,
        8,
        w,
        h,
        stride as i32,
    ))
}

fn scale_pixbuf_to_max(pb: Pixbuf, max_edge: i32) -> Pixbuf {
    let w = pb.width();
    let h = pb.height();
    let edge = w.max(h);
    if max_edge <= 0 || edge <= max_edge {
        return pb;
    }
    let scale = f64::from(max_edge) / f64::from(edge);
    let nw = (f64::from(w) * scale).round().max(1.0) as i32;
    let nh = (f64::from(h) * scale).round().max(1.0) as i32;
    pb.scale_simple(nw, nh, InterpType::Bilinear).unwrap_or(pb)
}
