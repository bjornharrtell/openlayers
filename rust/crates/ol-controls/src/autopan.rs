//! Pure overlay logic: `autoPan` delta (port of `Overlay#panIntoView`) and
//! positioning names/offsets. Builds natively.
use crate::logic::Positioning;

/// `[left, top, right, bottom]` of `inner` is inside `outer`.
pub fn rect_contains(outer: [f64; 4], inner: [f64; 4]) -> bool {
    outer[0] <= inner[0] && inner[2] <= outer[2] && outer[1] <= inner[1] && inner[3] <= outer[3]
}

/// Css px the map center must move so `overlay` fits inside `map` (both
/// `[left, top, right, bottom]`) with `margin` kept, or `[0, 0]` when it
/// already fits. Same algorithm as `Overlay#panIntoView`.
pub fn auto_pan_delta(map: [f64; 4], overlay: [f64; 4], margin: f64) -> [f64; 2] {
    if rect_contains(map, overlay) {
        return [0.0, 0.0];
    }
    crate::logic::pan_delta(map, overlay, margin)
}

/// The overlay rect `[left, top, right, bottom]` for an element of `size`
/// whose anchor pixel is `pixel + offset` (map-relative css px).
pub fn overlay_rect(pixel: [f64; 2], offset: [f64; 2], size: [f64; 2], p: Positioning) -> [f64; 4] {
    let (px, py) = p.shift_percent();
    let left = pixel[0] + offset[0] + size[0] * f64::from(px) / 100.0;
    let top = pixel[1] + offset[1] + size[1] * f64::from(py) / 100.0;
    [left, top, left + size[0], top + size[1]]
}

/// The `positioning` option name of `p`.
pub fn positioning_name(p: Positioning) -> &'static str {
    use Positioning::*;
    match p {
        BottomLeft => "bottom-left",
        BottomCenter => "bottom-center",
        BottomRight => "bottom-right",
        CenterLeft => "center-left",
        CenterCenter => "center-center",
        CenterRight => "center-right",
        TopLeft => "top-left",
        TopCenter => "top-center",
        TopRight => "top-right",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: [f64; 4] = [0.0, 0.0, 400.0, 300.0];

    #[test]
    fn inside_needs_no_pan() {
        assert_eq!(
            auto_pan_delta(MAP, [50.0, 50.0, 100.0, 100.0], 20.0),
            [0.0, 0.0]
        );
        assert_eq!(
            auto_pan_delta(MAP, [0.0, 0.0, 400.0, 300.0], 20.0),
            [0.0, 0.0]
        );
    }

    #[test]
    fn pans_past_each_edge_with_margin() {
        assert_eq!(
            auto_pan_delta(MAP, [-30.0, 10.0, 20.0, 50.0], 20.0),
            [-50.0, 0.0]
        );
        assert_eq!(
            auto_pan_delta(MAP, [380.0, 10.0, 430.0, 50.0], 10.0),
            [40.0, 0.0]
        );
        assert_eq!(
            auto_pan_delta(MAP, [10.0, -5.0, 50.0, 40.0], 0.0),
            [0.0, -5.0]
        );
        assert_eq!(
            auto_pan_delta(MAP, [10.0, 250.0, 50.0, 320.0], 20.0),
            [0.0, 40.0]
        );
        assert_eq!(
            auto_pan_delta(MAP, [-10.0, 290.0, 30.0, 310.0], 5.0),
            [-15.0, 15.0]
        );
    }

    #[test]
    fn rect_from_positioning() {
        let r = overlay_rect(
            [100.0, 100.0],
            [5.0, -5.0],
            [40.0, 20.0],
            Positioning::BottomCenter,
        );
        assert_eq!(r, [85.0, 75.0, 125.0, 95.0]);
        let r = overlay_rect([10.0, 10.0], [0.0, 0.0], [40.0, 20.0], Positioning::TopLeft);
        assert_eq!(r, [10.0, 10.0, 50.0, 30.0]);
        let r = overlay_rect(
            [10.0, 10.0],
            [0.0, 0.0],
            [40.0, 20.0],
            Positioning::CenterRight,
        );
        assert_eq!(r, [-30.0, 0.0, 10.0, 20.0]);
    }

    #[test]
    fn names_round_trip() {
        for n in [
            "bottom-left",
            "bottom-center",
            "bottom-right",
            "center-left",
            "center-center",
            "center-right",
            "top-left",
            "top-center",
            "top-right",
        ] {
            assert_eq!(positioning_name(Positioning::from_name(n).unwrap()), n);
        }
    }
}
