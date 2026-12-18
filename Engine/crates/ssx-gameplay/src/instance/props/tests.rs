use super::*;

const AT: PropTransform = PropTransform { position: [0.0, 0.0, 0.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: 1.0 };

fn cube() -> Arc<PropShape> {
    let c = |x: f32, y: f32, z: f32| Vec3::new(x - 0.5, y - 0.5, z - 0.5);
    let quads = [
        [c(0., 1., 0.), c(0., 1., 1.), c(1., 1., 1.), c(1., 1., 0.)],
        [c(0., 0., 0.), c(1., 0., 0.), c(1., 0., 1.), c(0., 0., 1.)],
        [c(1., 0., 0.), c(1., 1., 0.), c(1., 1., 1.), c(1., 0., 1.)],
        [c(0., 0., 0.), c(0., 0., 1.), c(0., 1., 1.), c(0., 1., 0.)],
        [c(0., 0., 1.), c(1., 0., 1.), c(1., 1., 1.), c(0., 1., 1.)],
        [c(0., 0., 0.), c(0., 1., 0.), c(1., 1., 0.), c(1., 0., 0.)],
    ];
    let tris: Vec<[Vec3; 3]> = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
    Arc::new(PropShape::new(&tris).expect("a cube"))
}

fn at(x: f32) -> PropTransform {
    PropTransform { position: [x, 0.0, 0.0], ..AT }
}

#[test]
fn spans_follow_the_orders_and_leave_the_view_after_a_second() {
    let mut p = Props::default();
    let a = p.create(100, "gm", "gm:object/box", cube(), at(0.0), (10, 20)).unwrap();
    p.moved(100, "gm", at(1.0), (11, 20)).unwrap();
    assert_eq!(p.records().len(), 1);
    p.moved(100, "gm", at(2.0), (30, 40)).unwrap();
    let b = p.create(200, "gm", "ssx:object/rail", cube(), at(5.0), (30, 40)).unwrap();
    assert_ne!(a, b);
    p.remove(100, "gm", 50).unwrap();
    let v = p.view(51).unwrap();
    let spans: Vec<_> = v.spans().iter().map(|s| (s.prop, s.from, s.until, s.transform.position[0])).collect();
    assert_eq!(spans, [(a, 20, Some(40), 1.0), (a, 40, Some(50), 2.0), (b, 40, None, 5.0)]);
    assert_eq!(v.objects(), ["gm:object/box", "ssx:object/rail"]);
    assert!(p.prune(70));
    assert_eq!(p.view(70).unwrap().spans().len(), 2);
    assert_eq!(p.solids().len(), 3);
    assert!(!p.prune(369));
    assert_eq!(p.solids().len(), 3);
    p.prune(370);
    assert_eq!(p.solids().len(), 2);
    assert_eq!(p.reset(), [200]);
    assert_eq!(p.create(300, "gm", "gm:object/box", cube(), at(0.0), (0, 1)), Ok(0), "ids start over");
}

#[test]
fn the_instance_refuses_what_its_bounds_and_owners_do_not_allow() {
    let mut p = Props::default();
    p.create(1, "a", "a:object/box", cube(), at(0.0), (0, 1)).unwrap();
    assert!(p.moved(1, "b", at(1.0), (2, 3)).unwrap_err().0.contains("another package"));
    assert!(p.remove(1, "b", 3).unwrap_err().0.contains("another package"));
    assert!(p.create(1, "a", "a:object/box", cube(), at(0.0), (2, 3)).unwrap_err().0.contains("placed already"));
    let huge = PropTransform { scale: 16.0, ..AT };
    let big = Arc::new(PropShape::new(&[[Vec3::ZERO, Vec3::X * 40.0, Vec3::Z]]).unwrap());
    assert!(p.create(2, "a", "a:object/big", big, huge, (2, 3)).unwrap_err().0.contains("spans 640.0 m"));
    for k in 2..MAX_PROPS as u64 + 1 {
        p.create(k, "a", "a:object/box", cube(), at(0.0), (2, 3)).unwrap();
    }
    assert!(p.create(99, "a", "a:object/box", cube(), at(0.0), (2, 3)).unwrap_err().0.contains("48 props"));
    assert_eq!(p.withdraw("b", 4), Vec::<u64>::new());
    assert_eq!(p.withdraw("a", 4).len(), MAX_PROPS);
    assert!(p.remove(1, "a", 5).unwrap_err().0.contains("not placed"));
    let tri = [Vec3::ZERO, Vec3::X, Vec3::Z];
    let largest = Arc::new(PropShape::new(&vec![tri; MAX_PROP_TRIANGLES]).unwrap());
    assert!(PropShape::new(&vec![tri; MAX_PROP_TRIANGLES + 1]).unwrap_err().contains("8193"));
    let mut q = Props::default();
    for k in 0..4 {
        q.create(k, "a", "a:object/large", largest.clone(), AT, (0, 1)).unwrap();
    }
    assert!(q.create(9, "a", "a:object/box", cube(), AT, (0, 1)).unwrap_err().0.contains("32780"));
    let mut r = Props::default();
    for k in 0..MAX_PROP_OBJECTS as u64 {
        r.create(k, "a", &format!("a:object/o{k}"), cube(), AT, (0, 1)).unwrap();
    }
    assert!(r.create(99, "a", "a:object/o99", cube(), AT, (0, 1)).unwrap_err().0.contains("17 objects"));
    assert!(PropShape::new(&[[Vec3::NAN, Vec3::X, Vec3::Z]]).is_err());
}

#[test]
fn an_order_takes_effect_no_earlier_than_the_one_before_it() {
    let mut p = Props::default();
    let a = p.create(1, "gm", "gm:object/box", cube(), at(0.0), (10, 20)).unwrap();
    p.moved(1, "gm", at(1.0), (12, 40)).unwrap();
    p.remove(1, "gm", 32).unwrap();
    let b = p.create(2, "gm", "gm:object/box", cube(), at(3.0), (13, 15)).unwrap();
    let spans: Vec<_> = p.view(14).unwrap().spans().iter().map(|s| (s.prop, s.from, s.until)).collect();
    assert_eq!(spans, [(a, 20, Some(40)), (b, 40, None)]);
    p.reset();
    let c = p.create(3, "gm", "gm:object/box", cube(), at(4.0), (20, 22)).unwrap();
    assert_eq!(p.view(22).unwrap().spans().iter().map(|s| (s.prop, s.from)).collect::<Vec<_>>(), [(c, 40)]);
}
