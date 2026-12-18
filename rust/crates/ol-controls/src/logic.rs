//! Pure logic of the small controls and of overlays.

/// Rotate control hides at rotation 0 when `auto_hide`.
pub fn rotate_hidden(rotation: f64, auto_hide: bool) -> bool {
    auto_hide && rotation == 0.0
}

/// CSS transform of the compass arrow.
pub fn compass_transform(rotation: f64) -> String {
    format!("rotate({rotation}rad)")
}

/// OpenLayers collapses the attribution on maps narrower than 600 px unless
/// the user set `collapsed`.
pub fn initial_collapsed(map_width: f64, user: Option<bool>) -> bool {
    user.unwrap_or(map_width < 600.0)
}

/// Attribution entries of visible layers: non-empty, in order, de-duplicated.
pub fn unique_attributions(items: impl IntoIterator<Item = (bool, String)>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (visible, a) in items {
        if visible && !a.is_empty() && !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// `<ul><li>..</li></ul>` HTML for the attribution list.
pub fn attributions_html(list: &[String]) -> String {
    let li: String = list.iter().map(|a| format!("<li>{a}</li>")).collect();
    format!("<ul>{li}</ul>")
}

/// Coordinate as `"x, y"` with `digits` fraction digits.
pub fn format_xy(c: [f64; 2], digits: usize) -> String {
    format!("{:.*}, {:.*}", digits, c[0], digits, c[1])
}

/// Replace `{x}` and `{y}` in a template (like `format` in ol/coordinate).
pub fn format_template(template: &str, c: [f64; 2], digits: usize) -> String {
    template
        .replace("{x}", &format!("{:.*}", digits, c[0]))
        .replace("{y}", &format!("{:.*}", digits, c[1]))
}

/// Anchor of an overlay relative to its pixel (`positioning` option).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Positioning {
    BottomLeft,
    BottomCenter,
    BottomRight,
    CenterLeft,
    CenterCenter,
    CenterRight,
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
}

impl Positioning {
    pub fn from_name(n: &str) -> Option<Self> {
        Some(match n {
            "bottom-left" => Self::BottomLeft,
            "bottom-center" => Self::BottomCenter,
            "bottom-right" => Self::BottomRight,
            "center-left" => Self::CenterLeft,
            "center-center" => Self::CenterCenter,
            "center-right" => Self::CenterRight,
            "top-left" => Self::TopLeft,
            "top-center" => Self::TopCenter,
            "top-right" => Self::TopRight,
            _ => return None,
        })
    }

    /// Element shift in percent of its size, `(x, y)`.
    pub fn shift_percent(self) -> (i32, i32) {
        use Positioning::*;
        let x = match self {
            BottomRight | CenterRight | TopRight => -100,
            BottomCenter | CenterCenter | TopCenter => -50,
            _ => 0,
        };
        let y = match self {
            BottomLeft | BottomCenter | BottomRight => -100,
            CenterLeft | CenterCenter | CenterRight => -50,
            _ => 0,
        };
        (x, y)
    }
}

/// CSS transform placing an overlay at `pixel + offset`.
pub fn overlay_transform(pixel: [f64; 2], offset: [f64; 2], p: Positioning) -> String {
    let (px, py) = p.shift_percent();
    format!(
        "translate({px}%, {py}%) translate({}px, {}px)",
        pixel[0] + offset[0],
        pixel[1] + offset[1]
    )
}

/// How far (css px) the map center must move so `overlay` lies inside `map`
/// (both `[left, top, right, bottom]`), with `margin` extra space.
pub fn pan_delta(map: [f64; 4], overlay: [f64; 4], margin: f64) -> [f64; 2] {
    let left = overlay[0] - map[0];
    let right = map[2] - overlay[2];
    let top = overlay[1] - map[1];
    let bottom = map[3] - overlay[3];
    let mut d = [0.0, 0.0];
    if left < 0.0 {
        d[0] = left - margin;
    } else if right < 0.0 {
        d[0] = right.abs() + margin;
    }
    if top < 0.0 {
        d[1] = top - margin;
    } else if bottom < 0.0 {
        d[1] = bottom.abs() + margin;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotate() {
        assert!(rotate_hidden(0.0, true));
        assert!(!rotate_hidden(0.0, false));
        assert!(!rotate_hidden(0.1, true));
        assert_eq!(compass_transform(0.5), "rotate(0.5rad)");
    }

    #[test]
    fn attribution_list() {
        let l = unique_attributions([
            (true, "a".to_string()),
            (false, "hidden".to_string()),
            (true, String::new()),
            (true, "a".to_string()),
            (true, "b".to_string()),
        ]);
        assert_eq!(l, ["a", "b"]);
        assert_eq!(attributions_html(&l), "<ul><li>a</li><li>b</li></ul>");
        assert!(initial_collapsed(300.0, None));
        assert!(!initial_collapsed(900.0, None));
        assert!(!initial_collapsed(300.0, Some(false)));
    }

    #[test]
    fn coordinate_format() {
        assert_eq!(format_xy([1.234, 5.0], 1), "1.2, 5.0");
        assert_eq!(format_template("{y}/{x}", [1.0, 2.0], 0), "2/1");
    }

    #[test]
    fn overlay_placement() {
        assert_eq!(
            overlay_transform([10.0, 20.0], [5.0, -5.0], Positioning::BottomCenter),
            "translate(-50%, -100%) translate(15px, 15px)"
        );
        assert_eq!(
            overlay_transform([0.0, 0.0], [0.0, 0.0], Positioning::default()),
            "translate(0%, 0%) translate(0px, 0px)"
        );
        assert_eq!(
            Positioning::from_name("center-right"),
            Some(Positioning::CenterRight)
        );
        assert_eq!(Positioning::from_name("x"), None);
    }

    #[test]
    fn pan() {
        let map = [0.0, 0.0, 100.0, 100.0];
        assert_eq!(pan_delta(map, [10.0, 10.0, 50.0, 50.0], 20.0), [0.0, 0.0]);
        assert_eq!(
            pan_delta(map, [-10.0, 10.0, 50.0, 50.0], 20.0),
            [-30.0, 0.0]
        );
        assert_eq!(
            pan_delta(map, [60.0, 70.0, 130.0, 120.0], 20.0),
            [50.0, 40.0]
        );
    }
}
