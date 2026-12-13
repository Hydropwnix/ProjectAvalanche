use super::*;
use crate::avm1::Vm;
use crate::display::Player;
use crate::display::hit::HitMeshes;
use crate::display::hit::tests::hit_movie;
use crate::display::tests::empty_lib;
use crate::geom::Mat2d;
use crate::library::{CharRef, Library};

struct World {
    vm: Vm,
    lib: Library,
    player: Player,
    row: InstanceId,
    toggle: InstanceId,
    other: InstanceId,
}

impl World {
    fn new(members: &[&str]) -> World {
        let mut lib = empty_lib();
        let m = hit_movie(&mut lib, Vec::new());
        let mut vm = Vm::new();
        let mut player = Player::new();
        vm.load_level(&mut lib, &mut player, m, 0);
        let root = player.levels[&0];
        let row = player.create_empty_movie_clip(root, "row", 1).expect("row");
        let toggle = player.create_empty_movie_clip(row, "mcToggle", 1).expect("toggle");
        let other = player.create_empty_movie_clip(root, "other", 2).expect("other");
        let square = CharRef { movie: m, id: 20 };
        for (parent, name, depth, x) in
            [(toggle, "mcArrowLeft", 1, 0.0), (toggle, "mcArrowRight", 2, 100.0), (other, "mcArrowLeft", 1, 0.0)]
        {
            let a = player.place_character(&lib, parent, square, depth).expect(name);
            player.set_name(a, name);
            if let Some(i) = player.get_mut(a) {
                i.matrix = Mat2d::translate(x * 20.0, 0.0);
            }
        }
        if let Some(i) = player.get_mut(other) {
            i.matrix = Mat2d::translate(0.0, 200.0 * 20.0);
        }
        let mut w = World { vm, lib, player, row, toggle, other };
        {
            let mut cx = w.vm.ctx(&mut w.lib, &mut w.player);
            let obj = Value::Object(cx.object_for(toggle));
            for name in members {
                cx.set_member(&obj, name, Value::Bool(true)).expect("a member");
            }
        }
        w
    }

    fn arrows(&mut self, cell: InstanceId, points: &[(f32, f32)]) -> (Vec<Button>, Vec<Option<Button>>) {
        let cx = self.vm.ctx(&mut self.lib, &mut self.player);
        let all = toggle_arrows(&cx, cell).into_iter().map(|(_, b)| b).collect();
        let mut meshes = HitMeshes::default();
        let mut hit = Hit { player: cx.player, lib: cx.lib, meshes: &mut meshes };
        let under = points.iter().map(|&(x, y)| toggle_arrow(&cx, &mut hit, cell, (x * 20.0, y * 20.0))).collect();
        (all, under)
    }
}

const TOGGLE: [&str; 4] = ["Next", "Previous", "SetOnPublishCallback", "IsHighlighted"];

#[test]
fn a_toggles_arrows_are_the_d_pads_left_and_right() {
    let mut w = World::new(&TOGGLE);
    let (all, under) = w.arrows(w.row, &[(5.0, 5.0), (105.0, 5.0), (50.0, 5.0), (5.0, 205.0)]);
    assert_eq!(all, [Button::DpadLeft, Button::DpadRight]);
    assert_eq!(under, [Some(Button::DpadLeft), Some(Button::DpadRight), None, None]);
}

#[test]
fn a_clip_without_the_toggles_members_has_no_arrows() {
    let mut w = World::new(&["Next", "Previous"]);
    let (all, under) = w.arrows(w.row, &[(5.0, 5.0)]);
    assert!(all.is_empty());
    assert_eq!(under, [None]);
}

#[test]
fn only_the_cells_own_shown_arrows_count() {
    let mut w = World::new(&TOGGLE);
    let (all, _) = w.arrows(w.other, &[]);
    assert!(all.is_empty());
    let left = w.player.child_by_name(w.toggle, "mcArrowLeft", true).expect("left");
    if let Some(i) = w.player.get_mut(left) {
        i.visible = false;
    }
    let (all, under) = w.arrows(w.row, &[(5.0, 5.0), (105.0, 5.0)]);
    assert_eq!(all, [Button::DpadRight]);
    assert_eq!(under, [None, Some(Button::DpadRight)]);
    if let Some(i) = w.player.get_mut(w.toggle) {
        i.visible = false;
    }
    let (all, under) = w.arrows(w.row, &[(105.0, 5.0)]);
    assert!(all.is_empty());
    assert_eq!(under, [None]);
}
