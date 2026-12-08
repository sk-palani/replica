//! Zoom and pan for the Compare wipe.
//!
//! Zoom `1.0` is fit (the photo covers the view). Actual size is `1 / cover_scale`,
//! so one source pixel is one screen pixel. Pan is in view pixels; positive moves
//! the photo right and down.

/// Cover-fit scale: source pixels → view pixels when the photo fills the view.
pub fn cover_scale(src_w: f64, src_h: f64, dest_w: f64, dest_h: f64) -> f64 {
    if src_w <= 0.0 || src_h <= 0.0 || dest_w <= 0.0 || dest_h <= 0.0 {
        return 1.0;
    }
    (dest_w / src_w).max(dest_h / src_h)
}

/// Zoom multiplier that shows the photo at one source pixel per screen pixel.
pub fn zoom_for_actual_pixels(cover: f64) -> f64 {
    if cover <= f64::EPSILON {
        1.0
    } else {
        1.0 / cover
    }
}

/// Fit is `1.0`. The range includes fit and actual size, and up to 4× actual size.
pub fn clamp_zoom(zoom: f64, actual: f64) -> f64 {
    let min = actual.min(1.0);
    let max = (actual * 4.0).max(8.0);
    zoom.clamp(min, max)
}

/// How far the photo may slide on one axis before a sliver would leave the view.
pub fn pan_limit(dest: f64, zoom: f64) -> f64 {
    if zoom <= 1.0 {
        0.0
    } else {
        dest * (zoom - 1.0) / 2.0
    }
}

pub fn clamp_pan(pan: f64, dest: f64, zoom: f64) -> f64 {
    let limit = pan_limit(dest, zoom);
    pan.clamp(-limit, limit)
}

/// Keep the image point under `cursor` fixed when zoom changes.
/// `center` is the midpoint of that axis. `pan` is the pan before the zoom change.
pub fn pan_for_zoom(old_zoom: f64, new_zoom: f64, cursor: f64, center: f64, pan: f64) -> f64 {
    if old_zoom <= f64::EPSILON {
        return pan;
    }
    let image_at = (cursor - center - pan) / old_zoom + center;
    cursor - center - (image_at - center) * new_zoom
}

/// "Fit" at cover, otherwise magnification against actual pixels ("100%").
pub fn zoom_label(zoom: f64, actual: f64) -> String {
    if (zoom - 1.0).abs() < 0.02 {
        "Fit".to_string()
    } else {
        let pct = if actual <= f64::EPSILON {
            100.0
        } else {
            zoom / actual * 100.0
        };
        format!("{}%", pct.round() as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_size_inverts_cover_scale() {
        let cover = cover_scale(4000.0, 3000.0, 800.0, 600.0);
        assert!((cover - 0.2).abs() < 1e-9);
        let actual = zoom_for_actual_pixels(cover);
        assert!((actual - 5.0).abs() < 1e-9);
        assert!((clamp_zoom(actual, actual) - 5.0).abs() < 1e-9);
        assert!((clamp_zoom(100.0, actual) - 20.0).abs() < 1e-9);
        assert!((clamp_zoom(0.1, actual) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn pan_stays_inside_the_zoomed_photo() {
        assert_eq!(pan_limit(800.0, 1.0), 0.0);
        assert!((pan_limit(800.0, 2.0) - 400.0).abs() < 1e-9);
        assert!((clamp_pan(900.0, 800.0, 2.0) - 400.0).abs() < 1e-9);
        assert!((clamp_pan(-20.0, 800.0, 0.5) - 0.0).abs() < 1e-9);
    }

    #[test]
    fn zoom_keeps_the_cursor_point() {
        // View is 200 wide, center 100. Zoom 1 → 2 with cursor at the center: pan stays 0.
        let pan = pan_for_zoom(1.0, 2.0, 100.0, 100.0, 0.0);
        assert!(pan.abs() < 1e-9);
        // Cursor at the left edge: that edge stays put, so the photo shifts right.
        let pan = pan_for_zoom(1.0, 2.0, 0.0, 100.0, 0.0);
        assert!(pan > 0.0);
    }

    #[test]
    fn label_says_fit_or_percent_of_actual() {
        assert_eq!(zoom_label(1.0, 5.0), "Fit");
        assert_eq!(zoom_label(5.0, 5.0), "100%");
        assert_eq!(zoom_label(10.0, 5.0), "200%");
    }
}
