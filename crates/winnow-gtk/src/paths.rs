//! Resolve Flatpak document-portal fuse paths to host paths.
//!
//! The folder picker inside a sandbox often returns `/run/user/<uid>/doc/<id>/…`
//! (canonicalized to `/run/flatpak/doc/<id>/…`). GIO Trash fails on those fuse
//! mounts, and the paths look like Flatpak internals in the UI.
//!
//! Prefer real host paths whenever we can find them — first via the
//! `document-portal.host-path` xattr (always present on portal mounts), then
//! via `Documents.Info`.

use std::path::{Component, Path, PathBuf};

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use tracing::debug;

const HOST_PATH_XATTR: &str = "xattr::document-portal.host-path";

/// Prefer a real host path when `path` is a document-portal fuse location.
pub fn prefer_host_path(path: &Path) -> PathBuf {
    if !is_document_portal_path(path) {
        return path.to_path_buf();
    }
    if let Some(host) = host_path_from_xattr(path) {
        debug!(
            portal = %path.display(),
            host = %host.display(),
            "resolved document portal path via xattr"
        );
        return host;
    }
    match resolve_document_portal_path(path) {
        Some(host) if host.exists() => {
            debug!(
                portal = %path.display(),
                host = %host.display(),
                "resolved document portal path via Documents.Info"
            );
            host
        }
        _ => path.to_path_buf(),
    }
}

/// True for `/run/user/<uid>/doc/…` or `/run/flatpak/doc/…`.
pub fn is_document_portal_path(path: &Path) -> bool {
    split_document_portal_path(path).is_some()
}

/// Read `xattr::document-portal.host-path` from the portal fuse node.
/// Works for both the granted folder and nested files.
pub fn host_path_from_xattr(path: &Path) -> Option<PathBuf> {
    let file = gio::File::for_path(path);
    let info = file
        .query_info(
            HOST_PATH_XATTR,
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok()?;
    let host = info.attribute_string(HOST_PATH_XATTR)?;
    if host.is_empty() {
        return None;
    }
    let host = PathBuf::from(host.as_str());
    if host.is_absolute() {
        Some(host)
    } else {
        Some(PathBuf::from("/").join(host))
    }
}

/// `/run/user/<uid>/doc/<id>/rest` or `/run/flatpak/doc/<id>/rest` → host path
/// via Documents.Info (may be NotAllowed inside the SDK).
pub fn resolve_document_portal_path(path: &Path) -> Option<PathBuf> {
    let (doc_id, relative) = split_document_portal_path(path)?;
    let host_root = document_host_path(&doc_id)?;
    Some(join_under_document_root(&host_root, &relative))
}

fn join_under_document_root(host_root: &Path, relative: &Path) -> PathBuf {
    if relative.as_os_str().is_empty() {
        return host_root.to_path_buf();
    }
    // Portal mounts the folder as `<doc_id>/<basename>/…`.
    let Some(basename) = host_root.file_name() else {
        return host_root.join(relative);
    };
    let mut comps = relative.components();
    if matches!(comps.next(), Some(Component::Normal(c)) if c == basename) {
        let rest: PathBuf = comps.collect();
        if rest.as_os_str().is_empty() {
            host_root.to_path_buf()
        } else {
            host_root.join(rest)
        }
    } else {
        host_root.join(relative)
    }
}

fn split_document_portal_path(path: &Path) -> Option<(String, PathBuf)> {
    let mut comps = path.components();
    if !matches!(comps.next(), Some(Component::RootDir)) {
        return None;
    }
    let first = match comps.next()? {
        Component::Normal(c) => c.to_str()?,
        _ => return None,
    };

    let doc_id = match first {
        "run" => match comps.next()? {
            Component::Normal(c) if c == "user" => {
                let _uid = comps.next()?;
                match comps.next()? {
                    Component::Normal(c) if c == "doc" => match comps.next()? {
                        Component::Normal(id) => id.to_string_lossy().into_owned(),
                        _ => return None,
                    },
                    _ => return None,
                }
            }
            Component::Normal(c) if c == "flatpak" => match comps.next()? {
                Component::Normal(c) if c == "doc" => match comps.next()? {
                    Component::Normal(id) => id.to_string_lossy().into_owned(),
                    _ => return None,
                },
                _ => return None,
            },
            _ => return None,
        },
        _ => return None,
    };

    let relative: PathBuf = comps.collect();
    Some((doc_id, relative))
}

fn document_host_path(doc_id: &str) -> Option<PathBuf> {
    let conn = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    // g_dbus_connection_call requires a tuple even for a single argument.
    let args = glib::Variant::tuple_from_iter([doc_id.to_variant()]);
    let reply = conn
        .call_sync(
            Some("org.freedesktop.portal.Documents"),
            "/org/freedesktop/portal/documents",
            "org.freedesktop.portal.Documents",
            "Info",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            5_000,
            gio::Cancellable::NONE,
        )
        .ok()?;

    // Reply: (ay path, a{sas} apps). Path may be a NUL-terminated byte array.
    let path_bytes = reply.child_value(0);
    let s = if path_bytes.type_().as_str() == "ay" {
        let data = path_bytes.data_as_bytes();
        let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
        std::str::from_utf8(&data[..end]).ok()?.to_string()
    } else if path_bytes.type_().as_str() == "s" {
        path_bytes.str()?.to_string()
    } else {
        debug!(
            ty = path_bytes.type_().as_str(),
            "unexpected Documents.Info path type"
        );
        return None;
    };
    if s.is_empty() {
        return None;
    }
    let path = PathBuf::from(&s);
    if path.is_absolute() {
        Some(path)
    } else {
        Some(PathBuf::from("/").join(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_user_and_flatpak_doc_paths() {
        let (id, rel) =
            split_document_portal_path(Path::new("/run/user/1001/doc/3541f732/Downloads/a.deb"))
                .unwrap();
        assert_eq!(id, "3541f732");
        assert_eq!(rel, PathBuf::from("Downloads/a.deb"));

        let (id, rel) =
            split_document_portal_path(Path::new("/run/flatpak/doc/3541f732/Downloads/a.deb"))
                .unwrap();
        assert_eq!(id, "3541f732");
        assert_eq!(rel, PathBuf::from("Downloads/a.deb"));

        assert!(split_document_portal_path(Path::new("/home/me/Downloads")).is_none());
    }

    #[test]
    fn joins_relative_under_host_root() {
        let host = PathBuf::from("/home/skpalani/Downloads");
        let joined = join_under_document_root(&host, Path::new("Downloads/a.deb"));
        assert_eq!(joined, PathBuf::from("/home/skpalani/Downloads/a.deb"));
    }

    #[test]
    fn does_not_collapse_common_names_without_xattr() {
        // Synthetic portal paths with no live fuse mount keep their identity.
        let a = Path::new("/run/flatpak/doc/aaaa1111/Downloads");
        let b = Path::new("/run/flatpak/doc/bbbb2222/Downloads");
        assert_ne!(prefer_host_path(a), prefer_host_path(b));
    }

    #[test]
    fn resolves_live_document_via_xattr_when_present() {
        let portal = Path::new("/run/flatpak/doc/ae31ebdc/Downloads");
        let alt = Path::new("/run/user/1001/doc/ae31ebdc/Downloads");
        let path = if portal.exists() {
            portal
        } else if alt.exists() {
            alt
        } else {
            return;
        };
        let host = prefer_host_path(path);
        assert!(
            !host.starts_with("/run/"),
            "still a portal path: {}",
            host.display()
        );
        assert!(host.is_dir(), "host path missing: {}", host.display());
    }
}
