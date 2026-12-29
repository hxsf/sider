//! AppKit global coordinates and the logical monitor coordinates exposed by
//! CPUI both use points. Only the y direction changes, even on Retina.
pub(super) fn pointer_screen(
    primary_top: f64,
    (px, py): (f64, f64),
    screens: impl Iterator<Item = (f64, f64, f64, f64)>,
) -> Option<(f32, f32)> {
    // Use the centre of the identified screen. A pointer at its lower
    // edge would otherwise fall on the next screen after flipping y.
    screens
        .filter(|&(x, y, w, h)| px >= x && px < x + w && py >= y && py < y + h)
        .find_map(|(x, y, w, h)| {
            let center = ((x + w / 2.0) as f32, (primary_top - y - h / 2.0) as f32);
            (center.0.is_finite() && center.1.is_finite()).then_some(center)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(point: (f64, f64)) -> Option<(f32, f32)> {
        let screens = [
            (0., 0., 1440., 900.),
            (-1920., -180., 1920., 1080.),
            (0., 900., 1280., 720.),
            (0., -1080., 1920., 1080.),
        ];
        pointer_screen(900., point, screens.into_iter())
    }

    #[test]
    fn monitors_left_above_and_below_primary_keep_their_logical_origin() {
        assert_eq!(screen((-40., 105.)), Some((-960., 540.)));
        assert_eq!(screen((500., 950.)), Some((640., -360.)));
        assert_eq!(screen((600., -10.)), Some((960., 1440.)));
    }

    #[test]
    fn common_edges_do_not_choose_the_wrong_screen_after_flipping_y() {
        assert_eq!(screen((0., 0.)), Some((720., 450.)));
        assert_eq!(screen((0., 900.)), Some((640., -360.)));
    }

    #[test]
    fn unavailable_or_disconnected_point_leaves_placement_to_the_host() {
        assert_eq!(screen((4000., 680.)), None);
        assert_eq!(screen((f64::NAN, 500.)), None);
    }
}
