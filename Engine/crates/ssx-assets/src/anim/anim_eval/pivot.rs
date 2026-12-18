use ssx_formats::vmx;

use super::state_flow::NEVER;
use crate::anim_graph::{Blend, JointPivot};
use crate::anim_pose::{AnimPose, Delta, PoseRig, StepPhysics, VALID_Q, VALID_T};

type V4 = [f32; 4];

const IDENTITY: V4 = [0.0, 0.0, 0.0, 1.0];
const INV_TWO_PI: f32 = f32::from_bits(0x3E22_F983);
const TWO_PI: f32 = f32::from_bits(0x40C9_0FDB);
const NO_AXIS: f32 = f32::from_bits(0x3780_0000);
const ROOT_SLERP_LIMIT: f32 = f32::from_bits(0x3F7F_BE77);
const CORRECTION_SLERP_LIMIT: f32 = f32::from_bits(0x3F7F_069E);
const DELTA_LAYOUT: &str = "DeltaTrajectory";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PivotCmd {
    pub w_old: f32,
    pub dw: f32,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PivotRun {
    pub count: u32,
    pub elapsed: f32,
    pub cmd: PivotCmd,
    pub r: V4,
    pub t: V4,
    pub signs: Vec<f32>,
    t_turn: Option<V4>,
}

impl PivotRun {
    pub fn new(pivot: &JointPivot) -> Self {
        PivotRun {
            count: 0,
            elapsed: 0.0,
            cmd: PivotCmd::default(),
            r: IDENTITY,
            t: [0.0; 4],
            signs: vec![0.0; pivot.root_children.len()],
            t_turn: None,
        }
    }

    pub fn remaining(&self, blend_time: f32) -> f32 {
        if self.count <= 1 { NEVER } else { blend_time - self.elapsed }
    }

    pub fn update(&mut self, blend: &Blend, pivot: &JointPivot, gs: &super::GameState, dt: f32) {
        if let Some(q) = self.t_turn.take() {
            let t = rotate3(conjugate(q), [self.t[0], self.t[1], self.t[2]]);
            self.t = [t[0], t[1], t[2], 0.0];
        }
        let step = {
            let dt = if -dt >= 0.0 { 0.0 } else { dt };
            let rem = self.remaining(blend.blend_time);
            if rem - dt >= 0.0 { dt } else { rem }
        };
        let fraction = |e: f32| {
            let bt = blend.blend_time;
            if bt > 0.0 {
                let f = e / bt;
                let f = if -f >= 0.0 { 0.0 } else { f };
                if 1.0 - f >= 0.0 { f } else { 1.0 }
            } else if e >= 0.0 {
                1.0
            } else {
                0.0
            }
        };
        let t0 = if self.count == 1 { 0.0 } else { fraction(self.elapsed) };
        self.elapsed += if self.count == 0 { 0.0 } else { step };
        let t1 = fraction(self.elapsed);
        let (w0, w1) = match self.count {
            0 => (1.0, 1.0),
            _ => (super::curve_weight(t0, blend.curve), super::curve_weight(t1, blend.curve)),
        };
        self.cmd = PivotCmd { w_old: w1, dw: w0 - w1, count: self.count };
        let (q, t) = if self.count == 1 { (self.r, self.t) } else { (IDENTITY, [0.0; 4]) };
        if let Some(s) = pivot.rotation_correction {
            gs.set_vector(s, q);
        }
        if let Some(s) = pivot.translation_correction {
            gs.set_vector(s, t);
        }
        if self.count == 1
            && pivot.instant_correction
            && let Some(s) = pivot.correction_pending
        {
            gs.set(s, 0.0);
        }
        self.count = self.count.saturating_add(1);
    }
}

impl PivotRun {
    pub fn job(&mut self, rig: &PoseRig, pivot: &JointPivot, poses: impl FnOnce() -> (AnimPose, AnimPose)) {
        if self.cmd.count == 0 {
            let (old, new) = poses();
            if let Some(p) = rig.node(&pivot.joint)
                && let (Some(o), Some(n)) = (old.pose.nodes.get(p), new.pose.nodes.get(p))
            {
                (self.r, self.t) = correction(o.rotation, o.translation, n.rotation, n.translation);
            }
            for (sign, name) in self.signs.iter_mut().zip(&pivot.root_children) {
                if let Some(i) = rig.node(name)
                    && let (Some(o), Some(n)) = (old.pose.nodes.get(i), new.pose.nodes.get(i))
                {
                    *sign = if vmx::ge(vmx::dot4(n.rotation, o.rotation), 0.0) { 1.0 } else { -1.0 };
                }
            }
        } else if rig.has_layout(DELTA_LAYOUT) && !pivot.instant_correction {
            self.t_turn = Some(if pivot.correct_rotation { towards(self.r, self.cmd.dw) } else { IDENTITY });
        }
    }

    pub fn pose(&self, rig: &PoseRig, pivot: &JointPivot, old: &mut AnimPose, new: &AnimPose) {
        let w = self.cmd.w_old;
        let roots: Vec<Option<usize>> = pivot.root_children.iter().map(|n| rig.node(n)).collect();
        let before: Vec<Option<(V4, u8)>> = roots
            .iter()
            .map(|r| r.and_then(|i| Some((old.pose.nodes.get(i)?.rotation, *old.valid_nodes.get(i)?))))
            .collect();
        old.blend(new, 1.0 - w);
        for ((&root, &prev), &sign) in roots.iter().zip(&before).zip(&self.signs) {
            let (Some(i), Some((q_old, valid_old))) = (root, prev) else { continue };
            let (Some(q_new), Some(&valid)) = (new.pose.nodes.get(i).map(|n| n.rotation), old.valid_nodes.get(i))
            else {
                continue;
            };
            if valid & VALID_Q != 0 && valid_old & VALID_Q != 0 {
                old.pose.nodes[i].rotation = root_slerp(q_new, q_old, sign, w);
            }
        }
        let (rot, trans) = (pivot.correct_rotation, pivot.correct_translation);
        if !rig.has_layout(DELTA_LAYOUT) || !pivot.instant_correction || self.cmd.count == 0 || !(rot || trans) {
            return;
        }
        let q = if rot { towards(conjugate(self.r), w) } else { IDENTITY };
        let owed: [f32; 3] = if trans {
            std::array::from_fn(|k| vmx::madd(w, vmx::sub(vmx::negate(self.t[k]), 0.0), 0.0))
        } else {
            [0.0; 3]
        };
        for i in roots.into_iter().flatten() {
            let (Some(n), Some(&valid)) = (old.pose.nodes.get_mut(i), old.valid_nodes.get(i)) else { continue };
            if valid & VALID_Q != 0 {
                n.rotation = quat_mul(q, n.rotation);
            }
            if valid & VALID_T != 0 {
                n.translation = rotate3(q, std::array::from_fn(|k| vmx::add(n.translation[k], owed[k])));
            }
        }
    }
}

impl PivotRun {
    pub fn delta(
        &self,
        rig: &PoseRig,
        pivot: &JointPivot,
        old: Delta,
        new: Delta,
        physics: Option<&StepPhysics>,
    ) -> Delta {
        let blended = Delta::blend(old, new, 1.0 - self.cmd.w_old, physics);
        if !rig.has_layout(DELTA_LAYOUT) || (old == Delta::None && new == Delta::None) {
            return blended;
        }
        let itb = pivot.instant_traj_blend;
        if self.cmd.count == 0 {
            return match (itb, new) {
                (false, _) => blended,
                (true, Delta::None) => Delta::Untraced,
                (true, x) => x,
            };
        }
        let (rot, trans, instant) = (pivot.correct_rotation, pivot.correct_translation, pivot.instant_correction);
        let first_correction = self.cmd.count == 1 && instant && (rot || trans);
        let partial = !instant && (rot || trans);
        let q_c = if rot && !instant { Some(towards(self.r, self.cmd.w_old)) } else { None };
        if !first_correction && !partial && q_c.is_none() {
            return if itb { new } else { Delta::ZERO };
        }
        let (mut dq, t) = match itb {
            true => match new.value(physics) {
                Some(v) => v,
                None => return Delta::Untraced,
            },
            false => (IDENTITY, [0.0; 3]),
        };
        let mut dt = rotate3(q_c.unwrap_or(IDENTITY), t);
        if first_correction {
            if rot {
                dq = quat_mul(dq, self.r);
            }
            if trans {
                let r = rotate3(self.r, dt);
                dt = std::array::from_fn(|k| vmx::add(self.t[k], r[k]));
            }
        } else if partial {
            let q2 = if rot { towards(self.r, self.cmd.dw) } else { IDENTITY };
            let moved: [f32; 3] = if trans {
                std::array::from_fn(|k| vmx::madd(self.cmd.dw, vmx::sub(self.t[k], 0.0), 0.0))
            } else {
                [0.0; 3]
            };
            dq = quat_mul(dq, q2);
            let r = rotate3(q2, dt);
            dt = std::array::from_fn(|k| vmx::add(moved[k], r[k]));
        }
        Delta::Value { q: dq, t: dt }
    }
}

fn correction(q_old: V4, t_old: [f32; 3], q_new: V4, t_new: [f32; 3]) -> (V4, V4) {
    let d = quat_mul(q_old, conjugate(q_new));
    let x = vmx::sub(1.0, vmx::mul(d[3], d[3]));
    let y = vmx::rsqrt(x);
    let v = vmx::mul(vmx::mul(vmx::acos(d[3]), 2.0), INV_TWO_PI);
    let f = vmx::sub(v, vmx::floor(v));
    let f = vmx::sub(f, if vmx::gt(f, 0.5) { 1.0 } else { 0.0 });
    let (s, c) = vmx::sin_cos(vmx::mul(vmx::mul(f, TWO_PI), 0.5));
    let axis = if vmx::ge(x, NO_AXIS) { d.map(|l| vmx::mul(l, y)) } else { [1.0, 0.0, 0.0, 0.0] };
    let r = [vmx::mul(axis[0], s), vmx::mul(axis[1], s), vmx::mul(axis[2], s), c];
    let turned = rotate3(r, t_new);
    (r, [vmx::sub(t_old[0], turned[0]), vmx::sub(t_old[1], turned[1]), vmx::sub(t_old[2], turned[2]), 0.0])
}

fn root_slerp(n: V4, o: V4, sign: f32, w: f32) -> V4 {
    let sign = if vmx::ge(sign, 0.0) { 1.0 } else { -1.0 };
    let o = o.map(|l| vmx::mul(l, sign));
    let one_less = vmx::sub(1.0, w);
    let d = vmx::dot4(n, o);
    let (a, b) = if vmx::gt(ROOT_SLERP_LIMIT, vmx::abs(d)) {
        let theta = vmx::acos(d);
        let inv = vmx::mul(vmx::recip(vmx::sin(theta)), 1.0);
        (vmx::mul(vmx::sin(vmx::mul(one_less, theta)), inv), vmx::mul(vmx::sin(vmx::mul(w, theta)), inv))
    } else {
        (one_less, w)
    };
    let q: V4 = std::array::from_fn(|k| vmx::madd(a, n[k], vmx::mul(b, o[k])));
    let y = vmx::rsqrt(vmx::dot4(q, q));
    q.map(|l| vmx::mul(l, y))
}

fn towards(r: V4, w: f32) -> V4 {
    let d = vmx::dot4(IDENTITY, r);
    let flip = vmx::gt(0.0, d);
    let (abs_d, p) = if flip { (vmx::negate(d), IDENTITY.map(vmx::negate)) } else { (d, IDENTITY) };
    if vmx::gt(abs_d, CORRECTION_SLERP_LIMIT) {
        let towards: V4 = std::array::from_fn(|k| vmx::madd(w, vmx::sub(r[k], p[k]), p[k]));
        let away: V4 = std::array::from_fn(|k| vmx::nmsub(vmx::add(r[k], p[k]), w, p[k]));
        let q = if vmx::gt(vmx::dot4(p, r), 0.0) { towards } else { away };
        let y = vmx::rsqrt(vmx::dot4(q, q));
        return q.map(|l| vmx::mul(l, y));
    }
    let theta = vmx::acos(abs_d);
    let [a, b, s] = [vmx::mul(vmx::sub(1.0, w), theta), vmx::mul(w, theta), theta].map(vmx::sin);
    let inv = vmx::recip(s);
    let (a, b) = (vmx::mul(a, inv), vmx::mul(b, inv));
    std::array::from_fn(|k| vmx::madd(r[k], b, vmx::mul(p[k], a)))
}

fn quat_mul(a: V4, b: V4) -> V4 {
    let (av, bv) = ([a[0], a[1], a[2]], [b[0], b[1], b[2]]);
    let c = cross(av, bv);
    let xyz: [f32; 3] = std::array::from_fn(|i| vmx::madd(av[i], b[3], vmx::madd(bv[i], a[3], c[i])));
    [xyz[0], xyz[1], xyz[2], vmx::sub(vmx::mul(a[3], b[3]), vmx::dot3(av, bv))]
}

fn conjugate(q: V4) -> V4 {
    [vmx::negate(q[0]), vmx::negate(q[1]), vmx::negate(q[2]), q[3]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let lane = |i: usize| vmx::nmsub(a[(i + 1) % 3], b[i], vmx::mul(a[i], b[(i + 1) % 3]));
    [lane(1), lane(2), lane(0)]
}

fn rotate3(q: V4, v: [f32; 3]) -> [f32; 3] {
    let qv = [q[0], q[1], q[2]];
    let c = cross(qv, v);
    let u: [f32; 3] = std::array::from_fn(|i| vmx::madd(q[3], v[i], c[i]));
    let c2 = cross(qv, u);
    std::array::from_fn(|i| vmx::madd(2.0, c2[i], v[i]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim_eval::{GameState, RandomState, curve_weight};
    use crate::character::Srt;
    use crate::rig_anim::RigPose;
    use ssx_formats::ant_anim::{Dof, DofType};

    fn pivot(instant: bool, signals: bool) -> JointPivot {
        JointPivot {
            joint: "Hips".into(),
            root_children: vec!["Hips".into(), "Board".into()],
            correct_rotation: true,
            correct_translation: false,
            instant_correction: instant,
            instant_traj_blend: true,
            translation_correction: signals.then_some(0),
            rotation_correction: signals.then_some(1),
            correction_pending: signals.then_some(2),
        }
    }

    fn blend(blend_time: f32, curve: i64) -> Blend {
        Blend { blend_time, curve, class: crate::anim_graph::PIVOT_BLEND.into(), ..Blend::default_transition() }
    }

    fn rig() -> PoseRig {
        let node = |n: &str| ssx_formats::crsf::SceneNode {
            parent: None,
            child_count: 0,
            name: n.to_string(),
            unk_a: 0,
            flags: 0,
            attributes: None,
            unk_group_flag: 0,
            kind: ssx_formats::crsf::NodeKind::Group,
        };
        let graph = ssx_formats::crsf::SceneGraph { nodes: ["AITrajectory", "Hips", "Board"].map(node).to_vec() };
        let dof = Dof { layout: DELTA_LAYOUT.into(), name: "deltaRotation".into(), ty: DofType::Quaternion };
        PoseRig::new(&graph, &[dof], &[])
    }

    fn axis_angle(axis: [f32; 3], a: f32) -> V4 {
        let (s, c) = (a * 0.5).sin_cos();
        [axis[0] * s, axis[1] * s, axis[2] * s, c]
    }

    fn close(a: &[f32], b: &[f32], eps: f32) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= eps)
    }

    fn state() -> GameState {
        GameState::from_values(vec![0.0; 3], RandomState::default())
    }

    #[test]
    fn a_zero_tick_blend_runs_two_updates() {
        let (b, p, gs) = (blend(0.0, 3), pivot(true, false), state());
        let mut run = PivotRun::new(&p);
        assert_eq!(run.remaining(0.0), NEVER);
        run.update(&b, &p, &gs, 2.0);
        assert_eq!(run.cmd, PivotCmd { w_old: 1.0, dw: 0.0, count: 0 });
        assert!(run.remaining(0.0) > 2.0);
        run.update(&b, &p, &gs, 2.0);
        assert_eq!(run.cmd, PivotCmd { w_old: 0.0, dw: 1.0, count: 1 });
        assert!(run.remaining(0.0) <= 2.0);
    }

    #[test]
    fn a_six_tick_blend_falls_by_the_curve() {
        let (b, p, gs) = (blend(6.0, 0), pivot(true, false), state());
        let mut run = PivotRun::new(&p);
        let c = |t: f32| curve_weight(t, 0);
        let mut cmds = Vec::new();
        while run.remaining(6.0) > 2.0 {
            run.update(&b, &p, &gs, 2.0);
            cmds.push(run.cmd);
        }
        let want = [(1.0, 0.0), (c(2.0 / 6.0), 1.0 - c(2.0 / 6.0)), (c(4.0 / 6.0), c(2.0 / 6.0) - c(4.0 / 6.0))];
        assert_eq!(cmds.len(), 3, "{cmds:?}");
        for (k, (cmd, (w, dw))) in cmds.iter().zip(want).enumerate() {
            assert!(close(&[cmd.w_old, cmd.dw], &[w, dw], 1e-6), "update {k}: {cmd:?}");
        }
    }

    #[test]
    fn the_correction_turns_the_new_pivot_onto_the_old() {
        let q_new = axis_angle([0.0, 1.0, 0.0], 0.4);
        let q_old = axis_angle([0.6, 0.0, 0.8], 2.9);
        let (t_new, t_old) = ([0.1, 1.0, 0.0], [0.0, 0.9, 0.2]);
        let (r, t) = correction(q_old, t_old, q_new, t_new);
        assert!(r[3] >= 0.0);
        assert!(close(&quat_mul(r, q_new), &q_old, 1e-4), "{r:?}");
        let turned = rotate3(r, t_new);
        assert!(close(&t[..3], &[t_old[0] - turned[0], t_old[1] - turned[1], t_old[2] - turned[2]], 1e-6));
        let neg = q_old.map(|x| -x);
        let (r2, _) = correction(neg, t_old, q_new, t_new);
        assert!(close(&r2, &r, 1e-4), "the far hemisphere gives the same R: {r2:?}");
        let (same, _) = correction(q_new, t_new, q_new, t_new);
        assert!(close(&same, &IDENTITY, 1e-3), "{same:?}");
    }

    #[test]
    fn the_second_update_reports_the_correction() {
        let (b, p, gs) = (blend(6.0, 0), pivot(true, true), state());
        gs.set(2, 1.0);
        let mut run = PivotRun::new(&p);
        run.update(&b, &p, &gs, 2.0);
        assert_eq!((gs.vector(1), gs.vector(0), gs.get(2)), (IDENTITY, [0.0; 4], 1.0));
        (run.r, run.t) = (axis_angle([0.0, 1.0, 0.0], 3.0), [1.0, 2.0, 3.0, 0.0]);
        run.update(&b, &p, &gs, 2.0);
        assert_eq!((gs.vector(1), gs.vector(0), gs.get(2)), (run.r, run.t, 0.0));
        run.update(&b, &p, &gs, 2.0);
        assert_eq!((gs.vector(1), gs.vector(0)), (IDENTITY, [0.0; 4]));
    }

    #[test]
    fn an_instant_correction_turns_the_trajectory_once() {
        let (rig, p) = (rig(), pivot(true, false));
        let mut run = PivotRun::new(&p);
        run.r = axis_angle([0.0, 1.0, 0.0], 3.1);
        let (dq, dt) = (axis_angle([1.0, 0.0, 0.0], 0.05), [0.0, -0.2, 0.0]);
        let (old, new) = (Delta::ZERO, Delta::Value { q: dq, t: dt });
        run.cmd = PivotCmd { w_old: 1.0, dw: 0.0, count: 0 };
        assert_eq!(run.delta(&rig, &p, old, new, None), new);
        run.cmd = PivotCmd { w_old: 0.0, dw: 1.0, count: 1 };
        match run.delta(&rig, &p, old, new, None) {
            Delta::Value { q, t } => assert!(close(&q, &quat_mul(dq, run.r), 0.0) && close(&t, &dt, 0.0)),
            d => panic!("{d:?}"),
        }
        assert_eq!(run.delta(&rig, &p, old, Delta::Physics, None), Delta::Untraced, "no simulation to turn");
        run.cmd.count = 2;
        assert_eq!(run.delta(&rig, &p, old, new, None), new);
        assert_eq!(run.delta(&rig, &p, old, Delta::Physics, None), Delta::Physics, "the new side's set as it is");
        assert_eq!(run.delta(&rig, &p, Delta::None, Delta::None, None), Delta::None);
    }

    #[test]
    fn a_spread_correction_adds_up_along_r() {
        let (rig, p, gs) = (rig(), pivot(false, false), state());
        let b = blend(6.0, 0);
        let mut run = PivotRun::new(&p);
        let r = axis_angle([0.0, 0.6, 0.8], 1.2);
        let mut total = IDENTITY;
        while run.remaining(6.0) > 1.0 {
            run.update(&b, &p, &gs, 1.0);
            run.r = r;
            if let Delta::Value { q, .. } = run.delta(&rig, &p, Delta::ZERO, Delta::ZERO, None) {
                total = quat_mul(total, q);
            }
        }
        let want = towards(r, 1.0 - run.cmd.w_old);
        assert!(run.cmd.w_old > 0.0 && close(&total, &want, 1e-4), "{total:?} {want:?}");
    }

    #[test]
    fn towards_runs_from_the_identity_to_r() {
        for r in [axis_angle([0.0, 1.0, 0.0], 2.0), axis_angle([1.0, 0.0, 0.0], 0.02)] {
            assert!(close(&towards(r, 0.0), &IDENTITY, 1e-5));
            assert!(close(&towards(r, 1.0), &r, 1e-5));
            let far = r.map(|x| -x);
            assert!(close(&towards(far, 0.0), &IDENTITY.map(|x| -x), 1e-5), "−I for r.w < 0");
        }
    }

    #[test]
    fn the_root_children_are_turned_back_by_what_is_owed() {
        let (rig, p) = (rig(), pivot(true, false));
        let srt = |q: V4| Srt { scale: [1.0; 3], rotation: q, translation: [0.0; 3] };
        let rest = RigPose { nodes: vec![srt(IDENTITY); 3], floats: Vec::new() };
        let (mut old, mut new) = (AnimPose::empty(&rest), AnimPose::empty(&rest));
        let (qo, qn) = (axis_angle([0.0, 1.0, 0.0], 0.3), axis_angle([0.0, 1.0, 0.0], 0.9));
        for (pose, q) in [(&mut old, qo), (&mut new, qn)] {
            pose.pose.nodes[1] = srt(q);
            pose.valid_nodes[1] = VALID_Q;
        }
        let mut run = PivotRun::new(&p);
        run.r = axis_angle([0.0, 1.0, 0.0], -0.6);
        run.signs = vec![1.0, 1.0];
        run.cmd = PivotCmd { w_old: 0.5, dw: 0.5, count: 1 };
        let mut out = old.clone();
        run.pose(&rig, &p, &mut out, &new);
        let mid = root_slerp(qn, qo, 1.0, 0.5);
        let want = quat_mul(towards([0.0, -run.r[1], 0.0, run.r[3]], 0.5), mid);
        assert!(close(&out.pose.nodes[1].rotation, &want, 1e-6), "{:?} {want:?}", out.pose.nodes[1].rotation);
        assert!(close(&mid, &axis_angle([0.0, 1.0, 0.0], 0.6), 1e-4), "the slerp's middle");
    }
}
