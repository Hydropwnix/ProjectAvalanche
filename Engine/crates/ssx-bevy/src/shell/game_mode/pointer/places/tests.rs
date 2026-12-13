use super::*;

fn region(package: &str, id: u64, rects: &[[f32; 4]]) -> PlaceRegion {
    PlaceRegion { package: package.into(), id, rects: rects.to_vec() }
}

fn pointer() -> PlacementPointer {
    let mut p = PlacementPointer::default();
    let hostile = region("hostile", 9, &[[100.0, 100.0, 50.0, 50.0]]);
    p.set_regions(vec![region("menus", 1, &[[100.0, 100.0, 400.0, 300.0]]), hostile]);
    p
}

fn kinds(v: &[PlaceInput]) -> Vec<(&str, u64, PlaceInputKind, f64, f64)> {
    v.iter().map(|i| (i.package.as_str(), i.id, i.kind, i.dx, i.dy)).collect()
}

const WHEEL: PlaceInputKind = PlaceInputKind::Wheel;

#[test]
fn the_wheel_over_a_drawing_goes_to_the_topmost_placement() {
    let mut p = pointer();
    assert!(p.wheel(2, (300.0, 300.0)) && p.wheel(1, (300.0, 300.0)));
    assert!(p.wheel(-1, (120.0, 120.0)), "the hostile one is on top there");
    assert!(!p.wheel(3, (600.0, 300.0)) && !p.wheel(3, (500.0, 300.0)), "off the drawings: the screen's");
    let got = p.take();
    assert_eq!(kinds(&got), [("menus", 1, WHEEL, 0.0, 3.0), ("hostile", 9, WHEEL, 0.0, -1.0)]);
    assert!(p.take().is_empty());
}

#[test]
fn a_click_stays_the_screens_and_a_drag_is_the_placements() {
    let mut p = pointer();
    let w = Vec2::new(400.0, 400.0);
    assert!(p.press(0, (300.0, 300.0), w));
    p.moved((301.0, 302.0), w + Vec2::new(DRAG_START, -DRAG_START));
    assert!(!p.dragging(), "within the drag rectangle");
    assert_eq!(p.release(0), Release::Click);
    assert!(p.take().is_empty());
    assert!(p.press(1, (300.0, 300.0), w));
    p.moved((310.0, 296.0), w + Vec2::new(DRAG_START + 1.0, 0.0));
    assert!(p.dragging());
    p.moved((700.0, 296.0), w + Vec2::new(600.0, 0.0));
    assert!(p.wheel(1, (700.0, 296.0)), "the drag's placement holds the wheel beyond its drawing");
    let got = p.take();
    assert_eq!(kinds(&got), [("menus", 1, PlaceInputKind::Drag(1), 400.0, -4.0)], "the right button");
    assert_eq!(kinds(&p.take()), [("menus", 1, WHEEL, 0.0, 1.0)]);
    assert_eq!(p.release(1), Release::DragEnd);
    assert!(!p.dragging() && p.take().is_empty());
    assert!(!p.press(0, (900.0, 600.0), w));
    assert_eq!(p.release(0), Release::Pass);
}

#[test]
fn one_press_at_a_time() {
    let mut p = pointer();
    let w = Vec2::ZERO;
    assert!(p.press(0, (300.0, 300.0), w));
    assert!(p.press(2, (900.0, 600.0), w), "kept, though off every drawing");
    assert_eq!(p.release(2), Release::Kept);
    assert_eq!(p.release(0), Release::Click);
    assert_eq!(p.release(2), Release::Pass);
}

#[test]
fn a_way_out_or_a_stop_gives_the_pointer_back_at_once() {
    let mut p = pointer();
    let w = Vec2::ZERO;
    assert!(p.press(0, (300.0, 300.0), w));
    assert!(!p.frame(false), "a press held back: dropped, no drag ended");
    assert_eq!(p.release(0), Release::Pass);
    assert!(p.press(0, (300.0, 300.0), w));
    p.moved((320.0, 300.0), Vec2::new(30.0, 0.0));
    assert!(!p.frame(true) && p.dragging());
    assert!(p.frame(false), "the drag ended: the screens get the pointer's place");
    assert!(!p.dragging());
    assert!(p.press(0, (300.0, 300.0), w));
    p.moved((350.0, 300.0), Vec2::new(50.0, 0.0));
    assert!(p.wheel(4, (350.0, 300.0)));
    p.set_regions(vec![region("hostile", 9, &[[100.0, 100.0, 50.0, 50.0]])]);
    assert!(!p.dragging() && p.take().is_empty());
    assert_eq!(p.release(0), Release::Pass);
    assert!(!p.wheel(1, (300.0, 300.0)), "no drawing of a placement there any more");
}

#[test]
fn the_sums_stay_finite() {
    let mut p = pointer();
    for _ in 0..10 {
        assert!(p.wheel(i32::MAX, (300.0, 300.0)));
    }
    assert_eq!(kinds(&p.take()), [("menus", 1, WHEEL, 0.0, 10.0 * f64::from(i32::MAX))]);
    assert!(p.press(0, (300.0, 300.0), Vec2::ZERO));
    p.moved((f32::NAN, 300.0), Vec2::splat(1.0e9));
    p.moved((300.0, f32::INFINITY), Vec2::splat(1.0e9));
    assert!(!p.dragging() && p.take().is_empty(), "a point not finite is no move");
    p.moved((f32::MAX, 300.0), Vec2::splat(1.0e9));
    p.moved((-f32::MAX, 300.0), Vec2::splat(-1.0e9));
    let got = p.take();
    assert!(!got.is_empty() && got.iter().all(|i| i.dx.is_finite() && i.dy.is_finite()), "{got:?}");
}
