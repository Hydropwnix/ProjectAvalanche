//! Each frame's LOD of every terrain render slot (one per refined `.subd` mesh) in each of the game's four views — the
//! camera and the sun's three shadow cascades — and the slots the streamer keeps (`Docs/file-formats/subd.md` "Each
//! frame", `performance.md` §23). The rules are plain functions of the slot's bounds, the view and the view distance
//! ([`super::ViewDistance`]): [`stream_selection`], [`slot_state`], [`far_state`], [`CascadeView`], [`cascade_lods`].

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use ssx_assets::lod::LOD_COUNT;

use super::material::SIMPLE_SET;
use crate::shadows::{CASCADES, CascadeFit, GameSun};

/// The LOD factors of every terrain slot (`CreateTerrainRenderSlot`): LOD `k` while the metric is at least factor `k`.
pub const LOD_FACTORS: [f32; LOD_COUNT] = [0.8, 0.4, 0.0];

/// View 0 draws a slot with the simple techniques while its near depth is over this ([0x8210FA74], 0x829BD6D8).
pub const SIMPLE_DEPTH: f32 = 125.0;

/// A view draws a slot while its near depth is under this over cos(½ view 0's horizontal opening angle) ([0x8210FA7C],
/// 0x829BD5E0): the original's view distance.
pub const CUT_OFF: f32 = 600.0;

/// The render slots the streamer fills (`InitializeTerrainRenderSlots` 0x829BA740 with 0xB4, from 0x82980C1C): the
/// streamer's capacity `[[+0x4C] + 4] + 0xC`.
pub const STREAM_SLOTS: usize = 180;

/// A mesh is streamed only while its priority is under this ([0x8210CE04], 0x8298CF50, `blt`).
pub const STREAM_DISTANCE: f32 = 600.0;

/// The proxy's push-back band (gProxyOverlapBlend (−1/120, 5, 120), 0x8211206C / 0x8202E79C / 0x82111F70: pushed back
/// fully to 120 m inside the cut-off, not at all from it on).
pub const PROXY_BAND: f32 = 120.0;

/// The distances one view distance sets (metres).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// The slots' cut-off distance (at most [`CUT_OFF`]: [`cut_off_depth`]).
    pub slots: f32,
    /// The streaming distance ([`stream_selection`]).
    pub stream: f32,
    /// The far detail's cut-off distance, over [`CUT_OFF`] only ([`far_state`]).
    pub far: Option<f32>,
    /// The distance from the eye the proxy is pushed back to (`k = saturate((push − d) / 120)`).
    pub proxy_push: f32,
    /// The view depth the proxy is clipped at (0x82112070: 480 m).
    pub proxy_clip: f32,
}

/// The distances of the view distance `meters`; at the original's 600 m the original's: the cut-off of [`CUT_OFF`],
/// the streaming of [`STREAM_DISTANCE`], no far detail, the proxy pushed back to 600 m and clipped at 480 m.
// PORT(choice): the view distance slider (metres; the console's is fixed at 600 m) stands for the 600 m of the cut-off
// ([0x8210FA7C]), the streaming ([0x8210CE04]) and the proxy's push-back (gProxyOverlapBlend's 5 = 600 / 120); nearer,
// the proxy's clip (480 m, 0x82112070) comes 120 m inside it; farther, the slots keep the 600 m cut-off and the far
// detail draws the rest out to it, the proxy clipped at 480 m as the original.
pub fn reach(meters: f32) -> Reach {
    let slots = meters.min(CUT_OFF);
    Reach {
        slots,
        stream: meters / CUT_OFF * STREAM_DISTANCE,
        far: (meters > CUT_OFF).then_some(meters),
        proxy_push: meters,
        proxy_clip: slots - PROXY_BAND,
    }
}

/// The size metric a view needs for a slot to be drawn at all: the cull kernels flag a slot outside (0xC0) unless its
/// metric is over the view's threshold (`vcmpgtfp` at 0x82D4955C, 0x82D49DF0), which `VisManager_SetupFrameViews`
/// 0x82FB66F0 sets per view: [0x8219CF38] for view 0, [0x8219CF3C] / [0x8219CF40] / [0x8219CF44] for the cascades.
pub const VIEW_MIN_METRIC: f32 = 0.002;
pub const CASCADE_MIN_METRIC: f32 = 0.02;

/// A mesh's streaming priority (the provider's vfunc +0x10, 0x8298CF10): the distance from the streaming position to
/// its box's centre less half the box's diagonal; the box is the mesh's control points' (the streaming record's
/// +0 / +0x10 / +0x20, all 495 records of siberia0401 checked against the cage in Xenia).
pub fn stream_priority(box_centre: Vec3, half_diagonal: f32, position: Vec3) -> f32 {
    box_centre.distance(position) - half_diagonal
}

/// The streamed meshes (0x82980EE8): of the records in their order (`records`, mesh indices) those whose priority is
/// under `distance` ([`STREAM_DISTANCE`] in the original), sorted by it as the game sorts them ([`game_sort`]), the
/// first [`STREAM_SLOTS`]; `streamed[i]` for mesh `i`.
pub fn stream_selection(
    priorities: &[f32],
    records: &[usize],
    distance: f32,
    order: &mut Vec<(f32, usize)>,
    streamed: &mut Vec<bool>,
) {
    order.clear();
    order.extend(records.iter().filter_map(|&i| priorities.get(i).filter(|&&p| p < distance).map(|&p| (p, i))));
    game_sort(order);
    streamed.clear();
    streamed.resize(priorities.len(), false);
    for &(_, i) in order.iter().take(STREAM_SLOTS) {
        streamed[i] = true;
    }
}

/// EASTL's `quick_sort` as the game's streamer runs it on its (priority, record) pairs, `a < b` on the priority alone
/// (0x82981CA0): introsort to runs of at most 28 (0xE0 bytes) with a depth budget of 2·⌊log₂ n⌋, then an insertion sort
/// over the first 28 (0x82981190) and an unguarded one over the rest (0x82981210). Equal priorities end in the order
/// these steps leave them, which depends on the records' order.
pub fn game_sort(v: &mut [(f32, usize)]) {
    const LIMIT: usize = 28;
    let n = v.len();
    if n == 0 {
        return;
    }
    quick_sort_impl(v, 0, n, 2 * n.ilog2());
    if n > LIMIT {
        insertion_sort(&mut v[..LIMIT]);
        insertion_sort_unguarded(v, LIMIT);
    } else {
        insertion_sort(v);
    }

    /// 0x82981BE0: partition while a run is longer than 28 and the budget lasts; the rest of a run whose budget ran
    /// out heap-sorted (`partial_sort` 0x82981848 with middle = last).
    fn quick_sort_impl(v: &mut [(f32, usize)], first: usize, mut last: usize, mut count: u32) {
        while last - first > LIMIT && count > 0 {
            let pivot = median(v[first], v[first + (last - first) / 2], v[last - 1]);
            let position = partition(v, first, last, pivot);
            count -= 1;
            quick_sort_impl(v, position, last, count);
            last = position;
        }
        if count == 0 {
            heap_sort(&mut v[first..last]);
        }
    }
}

fn less(a: (f32, usize), b: (f32, usize)) -> bool {
    a.0 < b.0
}

/// EASTL `median` (0x82981278).
fn median(a: (f32, usize), b: (f32, usize), c: (f32, usize)) -> (f32, usize) {
    match (less(a, b), less(b, c), less(a, c)) {
        (true, true, _) => b,
        (true, false, true) => c,
        (true, false, false) => a,
        (false, _, true) => a,
        (false, true, false) => c,
        (false, false, false) => b,
    }
}

/// EASTL `get_partition` (0x829817C0): Hoare's scheme around a copy of the pivot.
fn partition(v: &mut [(f32, usize)], mut first: usize, mut last: usize, pivot: (f32, usize)) -> usize {
    loop {
        while less(v[first], pivot) {
            first += 1;
        }
        last -= 1;
        while less(pivot, v[last]) {
            last -= 1;
        }
        if first >= last {
            return first;
        }
        v.swap(first, last);
        first += 1;
    }
}

/// EASTL `insertion_sort` (0x82981190): an element moves only past strictly greater ones.
fn insertion_sort(v: &mut [(f32, usize)]) {
    for sorted in 1..v.len() {
        let temp = v[sorted];
        let mut next = sorted;
        while next != 0 && less(temp, v[next - 1]) {
            v[next] = v[next - 1];
            next -= 1;
        }
        v[next] = temp;
    }
}

/// EASTL `insertion_sort_simple` (0x82981210) from `start` on: unguarded in the game, the partitions leave the smallest
/// element in the first 28 (the port's bound check never stops it on the priorities, which are never NaN).
fn insertion_sort_unguarded(v: &mut [(f32, usize)], start: usize) {
    for current in start..v.len() {
        let temp = v[current];
        let mut end = current;
        while end > 0 && less(temp, v[end - 1]) {
            v[end] = v[end - 1];
            end -= 1;
        }
        v[end] = temp;
    }
}

/// EASTL `make_heap` (0x829815B8) then `sort_heap` (0x829816D0, each step `pop_heap` → `adjust_heap` 0x829814D0).
fn heap_sort(v: &mut [(f32, usize)]) {
    let n = v.len();
    if n >= 2 {
        let mut parent = (n - 2) / 2 + 1;
        while parent != 0 {
            parent -= 1;
            adjust_heap(v, parent, n, parent, v[parent]);
        }
    }
    for last in (2..=n).rev() {
        let bottom = v[last - 1];
        v[last - 1] = v[0];
        adjust_heap(v, 0, last - 1, 0, bottom);
    }
}

/// EASTL `adjust_heap` (0x829814D0): the hole sifted down to a leaf, then `promote_heap` (0x829813B0) of `value`.
fn adjust_heap(v: &mut [(f32, usize)], top: usize, size: usize, mut position: usize, value: (f32, usize)) {
    let mut child = 2 * position + 2;
    while child < size {
        if less(v[child], v[child - 1]) {
            child -= 1;
        }
        v[position] = v[child];
        position = child;
        child = 2 * child + 2;
    }
    if child == size {
        v[position] = v[child - 1];
        position = child - 1;
    }
    while position > top {
        let parent = (position - 1) / 2;
        if !less(v[parent], value) {
            break;
        }
        v[position] = v[parent];
        position = parent;
    }
    v[position] = value;
}

/// The cut-off depth for a view distance `distance` (the original's [`CUT_OFF`]) and the size metric's tangent
/// `tan_min` (the 16:9 view's vertical half-angle): `distance` / cos(½ the horizontal opening angle), the angle
/// π − acos(n_left · n_right) of `Frustum_Build` 0x829E9AC0 (+0x180, the planes column 3 ± column 0 of view · projection)
/// kept at the visibility manager's +0x200 and used for every view; 1 / cos(atan t) = √(1 + t²).
pub fn cut_off_depth(distance: f32, tan_min: f32) -> f32 {
    let tan_h = tan_min * ssx_bevy_core::camera::GAME_ASPECT;
    distance * (1.0 + tan_h * tan_h).sqrt()
}

/// A slot's state in view 0 (0x829BD4F0): none when the kernel flagged it outside for its size (metric not over
/// [`VIEW_MIN_METRIC`]) or from the cut-off on (`bge`), else its LOD (none for a NaN metric) and whether with the
/// simple techniques (unless the near depth is at most 125 m, `ble`).
pub fn slot_state(metric: f32, near_depth: f32, cut_off: f32) -> Option<(usize, bool)> {
    // (a NaN metric is not over the threshold: `vcmpgtfp` false)
    if metric <= VIEW_MIN_METRIC || metric.is_nan() || near_depth >= cut_off {
        return None;
    }
    choose_lod(metric).map(|k| (k, near_depth > SIMPLE_DEPTH || near_depth.is_nan()))
}

/// Far detail (a view distance over the original's 600 m): a slot the original leaves to the proxy — not streamed, or
/// past the 600 m cut-off — drawn at LOD 2 with the simple techniques (the original's own far draw) while its near
/// depth is under `far_cut_off` (the view distance's [`cut_off_depth`]) and its size passes view 0's threshold.
// PORT(choice): the view distance slider above 600 m (the player's setting; the original draws the proxy there): the
// meshes the 180 slots and the 600 m cut-off leave out, at LOD 2 with the simple techniques, in view 0 only (the proxy
// they stand in for casts no shadow).
pub fn far_state(metric: f32, near_depth: f32, far_cut_off: f32) -> Option<(usize, bool)> {
    (metric > VIEW_MIN_METRIC && near_depth < far_cut_off).then_some((LOD_COUNT - 1, true))
}

/// The slot's LOD for a metric (0x829CC5B0): the first whose factor is at most the metric clamped at 0 (`fsel`, so a
/// NaN stays NaN and no LOD is drawn), else none.
pub fn choose_lod(metric: f32) -> Option<usize> {
    let m = if -metric >= 0.0 { 0.0 } else { metric };
    LOD_FACTORS.iter().position(|&f| f <= m)
}

/// The game's size metric's tangent: tan of half the 16:9 view's smaller opening angle (`camera.md` §11; the same rule
/// as `objects::update_object_lods`).
pub fn metric_tan(camera: &Camera) -> Option<f32> {
    let clip = camera.clip_from_view();
    let (tan_x, tan_y) = (1.0 / clip.x_axis.x.abs(), 1.0 / clip.y_axis.y.abs());
    let narrower = tan_x < tan_y * ssx_bevy_core::camera::GAME_ASPECT * (1.0 - 1e-4);
    let tan_min = if narrower {
        tan_x / ssx_bevy_core::camera::GAME_ASPECT
    } else {
        1.0 / clip.x_axis.x.abs().max(clip.y_axis.y.abs())
    };
    (tan_min.is_finite() && tan_min > 0.0).then_some(tan_min)
}

/// The size metric of a slot in view 0 (`VisCull_KernelPerspective` 0x82D48E40: r / (|c − eye| · tan)).
pub fn size_metric(centre: Vec3, radius: f32, eye: Vec3, tan: f32) -> f32 {
    let distance = centre.distance(eye);
    if distance > 0.0 { radius / (distance * tan) } else { f32::INFINITY }
}

/// Where a slot lies against a view's six planes (the cull kernels' flags: 0, 0x40 | the planes it crosses, 0xC0;
/// constants 0x83902E50 / 0x83902E30 / 0x83902DF0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Containment {
    Inside,
    Intersecting,
    Outside,
}

/// A shadow cascade as the visibility manager's views 1–3 have it (`VisManager_SetupFrameViews` 0x82FB66F0:
/// `Frustum_Build` 0x829E9AC0 of the light view and the cascade's orthographic projection, `ShadowMgr_FitShadows`
/// 0x82FC3DC8): the light view's rows R0, R1, R2 (world → light, no translation) and the cascade's box in it.
#[derive(Clone, Copy, Debug)]
pub struct CascadeView {
    pub light: Mat3,
    pub min: Vec3,
    pub max: Vec3,
}

impl CascadeView {
    /// The view of a cascade box as `shadows::game_cascade_boxes` fits it: x and y as they are, z as the projection
    /// takes it (the off-centre ortho draws light-view z from −max.z to −min.z).
    pub fn of_box(light: Mat3, min: Vec3, max: Vec3) -> Self {
        CascadeView { light, min: Vec3::new(min.x, min.y, -max.z), max: Vec3::new(max.x, max.y, -min.z) }
    }

    /// The box (centre, half extents) against the six planes of the cascade's box, as `VisCull_KernelOrtho` 0x82D49768
    /// tests the slot's bounds (`VisManager_SetBounds` 0x82D46048: centre, half extents): per plane the centre's
    /// distance `d` inside it against the box's reach `e = |n| · h`; outside when `d < −e`, crossing when `d < e`.
    pub fn containment(&self, centre: Vec3, half: Vec3) -> Containment {
        let c = self.light * centre;
        let rows = [self.light.row(0), self.light.row(1), self.light.row(2)];
        let reach = Vec3::from_array(rows.map(|r| r.abs().dot(half)));
        let (from_min, to_max) = (c - self.min, self.max - c);
        let mut result = Containment::Inside;
        for (d, e) in from_min
            .to_array()
            .into_iter()
            .zip(reach.to_array())
            .chain(to_max.to_array().into_iter().zip(reach.to_array()))
        {
            if d < -e {
                return Containment::Outside;
            }
            if d < e {
                result = Containment::Intersecting;
            }
        }
        result
    }

    /// The kernel's size metric: r / (½ min(width, height)) (the frustum's +0x1A0 / +0x1B0: the eye's distances to the
    /// side planes summed, the box's width and height).
    pub fn metric(&self, radius: f32) -> f32 {
        let size = self.max - self.min;
        radius / (0.5 * size.x.min(size.y))
    }

    /// The kernel's near depth: (c − eye) · −z − r with the eye the light view's, the world's origin (the light view
    /// has no translation: `ShadowMgr_FitShadows` builds it around a zero eye, 0x82FC3E38), and z its row R2.
    pub fn near_depth(&self, centre: Vec3, radius: f32) -> f32 {
        -self.light.row(2).dot(centre) - radius
    }
}

/// A slot in the three cascades: each one's containment (outside unless its metric passes [`CASCADE_MIN_METRIC`]),
/// metric and near depth.
pub fn cascade_slots(
    views: &[CascadeView; CASCADES],
    centre: Vec3,
    half: Vec3,
    radius: f32,
) -> [(Containment, f32, f32); CASCADES] {
    views.map(|v| {
        let metric = v.metric(radius);
        let containment = if metric > CASCADE_MIN_METRIC { v.containment(centre, half) } else { Containment::Outside };
        (containment, metric, v.near_depth(centre, radius))
    })
}

/// The terrain's cascade skip (0x829BC920, called by the draw list 0x829BD4F0 with the view): cascade `i` (0-based: the
/// visibility manager's view `i + 1`) skips what an earlier cascade holds wholly. View 2 tests view 1's flag byte of
/// the slot (`[vis + 0x420][index]`), view 3 view 1's and view 2's (`[vis + 0x600][index]`); a byte with its top two
/// bits clear (`& 0xC0 == 0`) skips: the cull kernel's inside, never crossing (0x40) or outside (0xC0, which a metric
/// not over the cascade's 0.02 also gives). Any other view skips nothing.
pub fn inside_an_earlier_cascade(slots: &[(Containment, f32, f32); CASCADES], i: usize) -> bool {
    slots[..i.min(CASCADES)].iter().any(|s| s.0 == Containment::Inside)
}

/// A streamed slot's LOD in each cascade (0x829BD4F0 for views 1–3): none outside, none inside an earlier cascade
/// ([`inside_an_earlier_cascade`]), none from the cut-off on, else the LOD of the cascade's metric. The simple
/// techniques are view 0's only.
pub fn cascade_lods(slots: &[(Containment, f32, f32); CASCADES], cut_off: f32) -> [Option<usize>; CASCADES] {
    std::array::from_fn(|i| {
        let (containment, metric, near_depth) = slots[i];
        if containment == Containment::Outside || inside_an_earlier_cascade(slots, i) || near_depth >= cut_off {
            return None;
        }
        choose_lod(metric)
    })
}

/// The position the streaming measures from: the ride's start while the streamer is its own provider
/// (`Ride::stream_from_start`), else the camera's eye (FMWorldManager +0x50; Xenia, Diamond Back: the provider
/// 0x838C8320 at the camera's position from the ride's start on, the start before).
// PORT(choice): without a ride (the asset viewer's fly camera) the streaming follows the camera; the game always rides a
// level.
pub fn stream_position(start: Option<Vec3>, eye: Vec3) -> Vec3 {
    start.unwrap_or(eye)
}

/// One render slot: its streaming box and record, its visibility bounds, its parts per LOD (one per face group) and what
/// each view draws of it.
pub(super) struct TerrainUnit {
    /// Centre and half diagonal of the mesh's control points' box (the streaming record's box).
    pub stream_centre: Vec3,
    pub stream_reach: f32,
    /// Centre, half extents and radius of the box around the refined, undisplaced vertices (`JobCreateGameObject`
    /// 0x82A04750 → slot +0x20 → `VisManager_SetBounds` 0x82D46048, type 1: c = (min + max) / 2, h = max − c,
    /// r = |h|).
    pub centre: Vec3,
    pub half: Vec3,
    pub radius: f32,
    /// The streaming record's place (the world's id list +0x7C, built by the drop's poll 0x82924468): its file's place in
    /// the drop's `Meshes` list, the mesh's in the file's tree walk (0x829260A8); a mesh the walk does not reach
    /// (`usize::MAX`, none on the disc) has no record and is never streamed.
    pub record: (usize, usize),
    /// Per LOD its parts (indices into `path::TerrainPath`'s) and their technique set (a face group, or [`SIMPLE_SET`]
    /// for triangles only the simple techniques draw).
    pub parts: [Vec<(usize, usize)>; LOD_COUNT],
    /// The carrier (`path::TerrainPath`'s, one per material) per technique set (None: drawn grey, no vault material).
    carriers: Option<[usize; SIMPLE_SET + 1]>,
    /// Per LOD its list's triangles (for the log).
    triangles: [usize; LOD_COUNT],
    /// View 0's LOD and whether with the simple techniques; each cascade's LOD; None = not drawn.
    main: Option<(usize, bool)>,
    cascades: [Option<usize>; CASCADES],
}

impl TerrainUnit {
    pub fn new(
        stream: (Vec3, f32),
        bounds: (Vec3, Vec3, f32),
        record: (usize, usize),
        parts: [Vec<(usize, usize)>; LOD_COUNT],
        carriers: Option<[usize; SIMPLE_SET + 1]>,
        triangles: [usize; LOD_COUNT],
    ) -> Self {
        let ((stream_centre, stream_reach), (centre, half, radius)) = (stream, bounds);
        TerrainUnit {
            stream_centre,
            stream_reach,
            centre,
            half,
            radius,
            record,
            parts,
            carriers,
            triangles,
            main: None,
            cascades: [None; CASCADES],
        }
    }

    /// The LODs `view` may draw of the slot this frame: view 0's, cascade `i`'s, or any of those for another view.
    fn lods_in(&self, view: SlotView) -> [bool; LOD_COUNT] {
        let mut lods = [false; LOD_COUNT];
        let mut mark = |lod: Option<usize>| {
            if let Some(l) = lod.and_then(|k| lods.get_mut(k)) {
                *l = true;
            }
        };
        match view {
            SlotView::Main => mark(self.main.map(|(k, _)| k)),
            SlotView::Cascade(i) => mark(self.cascades.get(i).copied().flatten()),
            SlotView::Other => {
                mark(self.main.map(|(k, _)| k));
                self.cascades.iter().for_each(|&c| mark(c));
            }
        }
        lods
    }

    /// Whether view 0 draws the part (`lod`, technique set `set`).
    fn main_draws(&self, lod: usize, set: usize) -> bool {
        self.main.is_some_and(|(k, simple)| k == lod && (simple || set != SIMPLE_SET))
    }

    /// Whether cascade `i` draws the part: the full effect's `render_shadowbuffer` over the face groups' ranges
    /// (+0xF0…+0xFC, 0x829BE7CC), never the simple techniques' whole list.
    fn cascade_draws(&self, i: usize, lod: usize, set: usize) -> bool {
        set != SIMPLE_SET && self.cascades.get(i).copied().flatten() == Some(lod)
    }

    /// The carrier view 0 draws the part (`lod`, `set`) with, if it draws it: the simple techniques' material while view
    /// 0 draws the slot with them, else the part's own (`own`: its face group's, or the grey one without a vault
    /// material, which no technique changes).
    fn main_carrier(&self, lod: usize, set: usize, own: usize) -> Option<usize> {
        if !self.main_draws(lod, set) {
            return None;
        }
        let simple = self.main.is_some_and(|(_, simple)| simple);
        Some(match self.carriers {
            Some(carriers) if simple => carriers[SIMPLE_SET],
            _ => own,
        })
    }

    /// The carrier cascade `i` draws the part with, if it draws it: view 0's where view 0 draws the part too, else the
    /// part's own (a draw only the cascades make keeps its group's: their pass is the full effect's either way).
    fn cascade_carrier(&self, i: usize, lod: usize, set: usize, own: usize) -> Option<usize> {
        self.cascade_draws(i, lod, set).then(|| self.main_carrier(lod, set, own).unwrap_or(own))
    }

    /// The carrier any other view draws the part with, if view 0 or a cascade draws it: the views the slot's choice
    /// is not made for draw every part one of its views draws, with that part's material.
    fn shown_carrier(&self, lod: usize, set: usize, own: usize) -> Option<usize> {
        let shown = self.main_draws(lod, set) || (0..CASCADES).any(|c| self.cascade_draws(c, lod, set));
        shown.then(|| self.main_carrier(lod, set, own).unwrap_or(own))
    }
}

/// Which slot, LOD and technique set a terrain part draws (`path::terrain_views`).
#[derive(Clone, Copy, Debug)]
pub struct TerrainPart {
    unit: usize,
    lod: usize,
    set: usize,
}

impl TerrainPart {
    pub(super) fn new(unit: usize, lod: usize, set: usize) -> Self {
        TerrainPart { unit, lod, set }
    }
}

/// A view the slots' choices are read for: view 0 (the level camera), the sun's cascade `i` for it, or any other view
/// (it draws every part view 0 or a cascade draws).
#[derive(Clone, Copy)]
pub(super) enum SlotView {
    Main,
    Cascade(usize),
    Other,
}

/// The level's terrain slots.
#[derive(Resource, Default)]
pub struct TerrainLods {
    pub(super) units: Vec<TerrainUnit>,
    /// The units in their records' order ([`TerrainUnit::record`]), once built.
    records: Option<Vec<usize>>,
    /// The camera the views were chosen for (its lists and the sun's cascades for it are filtered).
    camera: Option<Entity>,
    /// The sun's cascades for that camera this frame (none without a fitted sun).
    cascade_views: Option<[CascadeView; CASCADES]>,
    /// Each frame's priorities, sort order and streamed flags (kept to reuse their memory).
    priorities: Vec<f32>,
    order: Vec<(f32, usize)>,
    streamed: Vec<bool>,
    /// The last logged counts and when.
    logged: (Counts, f32),
}

impl TerrainLods {
    pub(super) fn push(&mut self, unit: TerrainUnit) {
        self.units.push(unit);
        self.records = None;
    }

    pub(super) fn len(&self) -> usize {
        self.units.len()
    }

    /// The camera the views were chosen for this frame.
    pub(super) fn camera(&self) -> Option<Entity> {
        self.camera
    }

    /// The sun's cascades for that camera this frame.
    pub(super) fn cascade_views(&self) -> Option<&[CascadeView; CASCADES]> {
        self.cascade_views.as_ref()
    }

    /// The parts (`path::TerrainPath`'s indices) of the LODs `view` may draw this frame, slot by slot: the parts it
    /// draws are among them ([`Self::carrier`] says which).
    pub(super) fn candidates(&self, view: SlotView) -> impl Iterator<Item = usize> + '_ {
        self.units.iter().flat_map(move |unit| {
            let lods = unit.lods_in(view);
            unit.parts.iter().zip(lods).filter(|&(_, drawn)| drawn).flat_map(|(parts, _)| parts.iter().map(|&(i, _)| i))
        })
    }

    /// The carrier `view` draws a slot's part with this frame, if it draws it (`own`: the part's own carrier).
    pub(super) fn carrier(&self, part: &TerrainPart, view: SlotView, own: usize) -> Option<usize> {
        let unit = self.units.get(part.unit)?;
        match view {
            SlotView::Main => unit.main_carrier(part.lod, part.set, own),
            SlotView::Cascade(i) => unit.cascade_carrier(i, part.lod, part.set, own),
            SlotView::Other => unit.shown_carrier(part.lod, part.set, own),
        }
    }
}

#[cfg(test)]
impl TerrainLods {
    /// No slots, the sun's cascades `views` this frame.
    pub(super) fn with_cascade_views(views: [CascadeView; CASCADES]) -> Self {
        TerrainLods { cascade_views: Some(views), ..default() }
    }
}

/// Per frame: per LOD and none in view 0, simple, far detail, the drawn lists' triangles and LOD 0's, streamed, the
/// drawn face-group draws and LOD 0's, and the slots each cascade draws.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Counts {
    main: [usize; LOD_COUNT + 1],
    simple: usize,
    far: usize,
    triangles: (usize, usize),
    streamed: usize,
    draws: (usize, usize),
    cascades: [usize; CASCADES],
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        PostUpdate,
        update_terrain_lods
            .after(TransformSystems::Propagate)
            .after(bevy::camera::CameraUpdateSystems)
            .after(crate::shadows::fit_cascades)
            // the streaming position: the frame's copy of the ride's
            .after(ssx_bevy_core::ride_shared::RideRenderSync)
            .before(VisibilitySystems::VisibilityPropagate),
    );
    ssx_bevy_core::level_scope::scoped::<TerrainLods>(app);
}

/// The units with a streaming record, in the records' order ([`TerrainUnit::record`]).
fn record_order(units: &[TerrainUnit]) -> Vec<usize> {
    let mut records: Vec<usize> = (0..units.len()).filter(|&i| units[i].record.1 != usize::MAX).collect();
    records.sort_by_key(|&i| units[i].record);
    records
}

/// Each frame: the streamed slots, each slot's choice in view 0 and in the three cascades, the far detail (the views'
/// lists of parts follow from them, `path::terrain_views`: a part's material the simple techniques' where view 0 draws
/// it with them). Logs the counts when they change (at most once a second).
fn update_terrain_lods(
    lods: Option<ResMut<TerrainLods>>,
    cameras: Query<(Entity, &Camera, &GlobalTransform), ssx_bevy_core::model_view::GameCamera3d>,
    suns: Query<&CascadeFit, With<GameSun>>,
    ride: Option<Res<ssx_bevy_core::ride_shared::RideRenderState>>,
    distance: Option<Res<super::ViewDistance>>,
    time: Res<Time>,
) {
    let Some(mut lods) = lods else { return };
    let Some((camera, projection, view)) = cameras.iter().find(|(_, c, _)| c.is_active) else { return };
    let Some(tan) = metric_tan(projection) else { return };
    let (eye, forward) = (view.translation(), view.forward().as_vec3());
    let reach = reach(distance.map_or(CUT_OFF, |d| d.meters()));
    let cut_off = cut_off_depth(reach.slots, tan);
    let far_cut_off = reach.far.map(|m| cut_off_depth(m, tan));
    let views = suns
        .iter()
        .find(|f| f.camera == Some(camera))
        .map(|f| f.boxes.map(|(min, max)| CascadeView::of_box(f.light, min, max)));
    let start = ride.and_then(|r| r.stream_from_start);
    let position = stream_position(start, eye);
    let TerrainLods { units, records, camera: chosen_for, cascade_views, priorities, order, streamed, logged } =
        &mut *lods;
    (*chosen_for, *cascade_views) = (Some(camera), views);
    let records = records.get_or_insert_with(|| record_order(units));
    priorities.clear();
    priorities.extend(units.iter().map(|u| stream_priority(u.stream_centre, u.stream_reach, position)));
    stream_selection(priorities, records, reach.stream, order, streamed);
    let mut counts = Counts { streamed: order.len().min(STREAM_SLOTS), ..default() };
    for (unit, &is_streamed) in units.iter_mut().zip(streamed.iter()) {
        let metric = size_metric(unit.centre, unit.radius, eye, tan);
        // view 0's near depth of the slot's sphere ([vis + 0x248])
        let near_depth = (unit.centre - eye).dot(forward) - unit.radius;
        // PORT(choice): a streamed mesh is drawn from the frame it is chosen and an unstreamed one hidden at once
        // (every mesh of the drop is kept in memory); the console loaded a chosen mesh from the disc and built its
        // render slot over the following frames (0x829807B0 states 1 → 2 → 3) and released it in two steps (3 → 4 → 5).
        let slot = if is_streamed { slot_state(metric, near_depth, cut_off) } else { None };
        let far = match (slot, far_cut_off) {
            (None, Some(far)) => far_state(metric, near_depth, far),
            _ => None,
        };
        let main = slot.or(far);
        let cascades = match &views {
            Some(views) if is_streamed => {
                cascade_lods(&cascade_slots(views, unit.centre, unit.half, unit.radius), cut_off)
            }
            _ => [None; CASCADES],
        };
        counts.main[main.map_or(LOD_COUNT, |(k, _)| k)] += 1;
        counts.simple += usize::from(main.is_some_and(|(_, simple)| simple));
        counts.far += usize::from(far.is_some());
        counts.triangles.0 += main.map_or(0, |(k, _)| unit.triangles[k]);
        counts.triangles.1 += unit.triangles[0];
        // the face groups' draws (the simple techniques draw the whole list, one more)
        counts.draws.0 +=
            main.map_or(0, |(k, simple)| unit.parts[k].iter().filter(|&&(_, set)| simple || set != SIMPLE_SET).count());
        counts.draws.1 += unit.parts[0].iter().filter(|&&(_, set)| set != SIMPLE_SET).count();
        for (n, lod) in counts.cascades.iter_mut().zip(cascades) {
            *n += usize::from(lod.is_some());
        }
        (unit.main, unit.cascades) = (main, cascades);
    }
    let now = time.elapsed_secs();
    if counts != logged.0 && now - logged.1 >= 1.0 {
        info!(
            "terrain LODs: {} streamed of {} (from the {}, {:.0} m); view 0: {} at LOD 0, {} at LOD 1, {} at LOD 2 ({} \
             simple, {} far detail), {} none (cut-off {cut_off:.0} m{}); {} of {} LOD-0 triangles, {} of {} LOD-0 draws \
             (before the views' culls); cascades {} / {} / {} slots",
            counts.streamed,
            units.len(),
            if start.is_some() { "ride's start" } else { "camera" },
            reach.stream,
            counts.main[0],
            counts.main[1],
            counts.main[2],
            counts.simple,
            counts.far,
            counts.main[LOD_COUNT],
            far_cut_off.map_or(String::new(), |f| format!(", far detail {f:.0} m")),
            counts.triangles.0,
            counts.triangles.1,
            counts.draws.0,
            counts.draws.1,
            counts.cascades[0],
            counts.cascades[1],
            counts.cascades[2],
        );
        *logged = (counts, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lod_by_factor() {
        assert_eq!(choose_lod(5.0), Some(0));
        assert_eq!(choose_lod(0.8), Some(0));
        assert_eq!(choose_lod(0.79), Some(1));
        assert_eq!(choose_lod(0.4), Some(1));
        assert_eq!(choose_lod(0.39), Some(2));
        assert_eq!(choose_lod(-1.0), Some(2));
        assert_eq!(choose_lod(f32::NAN), None);
    }

    fn sorted_records(keys: &[f32]) -> Vec<usize> {
        let mut v: Vec<(f32, usize)> = keys.iter().copied().zip(0..).collect();
        game_sort(&mut v);
        assert!(v.windows(2).all(|w| w[0].0 <= w[1].0), "not sorted");
        v.into_iter().map(|(_, r)| r).collect()
    }

    /// Equal priorities end in the order EASTL's introsort leaves them (the game's functions 0x82981CA0 … transcribed
    /// step by step and run on the same input: the orders below).
    #[test]
    fn equal_priorities_end_in_the_games_order() {
        // all equal, n ≤ 28: the insertion sort alone keeps the records' order
        assert_eq!(sorted_records(&[5.0; 10]), (0..10).collect::<Vec<_>>());
        // n > 28: partitions, then the two insertion sorts
        let keys: Vec<f32> = (0..40).map(|i| ((i * 7) % 5) as f32).collect();
        assert_eq!(
            sorted_records(&keys),
            [
                35, 30, 25, 20, 15, 10, 0, 5, 38, 8, 33, 13, 28, 23, 18, 3, 36, 31, 1, 26, 21, 16, 11, 6, 19, 24, 4,
                29, 14, 34, 9, 39, 22, 17, 2, 27, 12, 32, 7, 37
            ]
        );
        let keys: Vec<f32> = (0..200).map(|i| ((i * 37) % 10) as f32).collect();
        assert_eq!(
            sorted_records(&keys),
            [
                190, 180, 170, 160, 150, 140, 130, 120, 110, 100, 90, 80, 70, 60, 50, 40, 30, 20, 0, 10, 133, 123, 53,
                43, 143, 113, 153, 103, 3, 163, 33, 13, 63, 173, 93, 183, 23, 83, 193, 73, 96, 66, 106, 56, 86, 116,
                76, 126, 6, 46, 136, 146, 156, 36, 166, 16, 176, 26, 186, 196, 129, 119, 139, 149, 109, 159, 9, 99,
                169, 179, 89, 189, 79, 199, 59, 49, 39, 29, 19, 69, 102, 132, 62, 22, 122, 192, 182, 92, 142, 42, 172,
                52, 2, 12, 82, 152, 32, 72, 162, 112, 25, 125, 115, 185, 175, 135, 45, 5, 145, 15, 155, 35, 165, 55,
                75, 85, 195, 105, 65, 95, 18, 198, 78, 158, 168, 38, 148, 88, 68, 138, 98, 28, 8, 48, 118, 108, 188,
                128, 178, 58, 111, 161, 71, 31, 11, 81, 151, 121, 51, 171, 41, 181, 1, 91, 141, 101, 191, 21, 131, 61,
                194, 174, 24, 184, 74, 84, 94, 64, 104, 114, 54, 124, 14, 134, 44, 144, 4, 154, 34, 164, 137, 47, 177,
                127, 27, 147, 7, 117, 57, 187, 107, 157, 97, 167, 37, 17, 67, 87, 197, 77
            ]
        );
        // a run whose depth budget runs out: heap-sorted (partial_sort over 40 and 3 records)
        let base = [
            1, 2, 3, 61, 53, 5, 51, 7, 57, 9, 49, 11, 64, 13, 47, 15, 55, 17, 45, 19, 59, 21, 43, 62, 60, 58, 56, 54,
            52, 50, 48, 46, 0, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 44, 41, 42, 39, 40, 37, 38, 35, 36, 33, 34, 31, 32,
            29, 30, 27, 28, 25, 26, 23, 24,
        ];
        let keys: Vec<f32> = base.iter().map(|k| (k / 2) as f32).collect();
        assert_eq!(
            sorted_records(&keys),
            [
                32, 0, 2, 1, 33, 5, 34, 7, 35, 9, 36, 11, 37, 13, 38, 15, 39, 17, 40, 19, 41, 21, 62, 42, 63, 60, 58,
                61, 59, 56, 57, 54, 55, 52, 53, 50, 51, 48, 46, 49, 44, 47, 45, 22, 18, 43, 31, 14, 10, 30, 6, 29, 4,
                28, 16, 27, 8, 26, 25, 20, 3, 24, 23, 12
            ]
        );
        // distinct priorities: plainly sorted
        let keys: Vec<f32> = (0..300).map(|i| ((i * 7919) % 300) as f32).collect();
        let order = sorted_records(&keys);
        assert!(order.windows(2).all(|w| keys[w[0]] < keys[w[1]]));
    }

    #[test]
    fn streaming_measures_from_the_start_until_gameplay() {
        let (start, eye) = (Vec3::new(604.3, 659.1, -227.4), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(stream_position(Some(start), eye), start);
        assert_eq!(stream_position(None, eye), eye);
    }

    #[test]
    fn streaming_keeps_the_nearest_180_under_the_distance_in_record_order() {
        let centre = Vec3::new(100.0, 0.0, 0.0);
        // half the box's diagonal comes off the distance
        assert_eq!(stream_priority(centre, 30.0, Vec3::ZERO), 70.0);
        assert_eq!(stream_priority(centre, 130.0, Vec3::ZERO), -30.0);
        let (mut order, mut streamed) = (Vec::new(), Vec::new());
        // 600 itself is out (`blt`), NaN is out
        stream_selection(&[599.9, 600.0, f32::NAN, -5.0], &[0, 1, 2, 3], STREAM_DISTANCE, &mut order, &mut streamed);
        assert_eq!(streamed, [true, false, false, true]);
        // a nearer distance
        stream_selection(&[299.9, 300.0, 10.0], &[0, 1, 2], 300.0, &mut order, &mut streamed);
        assert_eq!(streamed, [true, false, true]);
        // 200 candidates: the 180 lowest
        let priorities: Vec<f32> = (0..200).rev().map(|i| i as f32).collect();
        let records: Vec<usize> = (0..200).collect();
        stream_selection(&priorities, &records, STREAM_DISTANCE, &mut order, &mut streamed);
        assert_eq!(streamed.iter().filter(|&&s| s).count(), STREAM_SLOTS);
        assert!(streamed[20..].iter().all(|&s| s) && streamed[..20].iter().all(|&s| !s));
        // 200 equal ones: which 180 depends on the records' order; a mesh without a record is never streamed
        let equal = vec![1.0; 200];
        stream_selection(&equal, &records, STREAM_DISTANCE, &mut order, &mut streamed);
        let first: Vec<usize> = (0..200).filter(|&i| streamed[i]).collect();
        let reversed: Vec<usize> = (0..200).rev().collect();
        stream_selection(&equal, &reversed, STREAM_DISTANCE, &mut order, &mut streamed);
        let second: Vec<usize> = (0..200).filter(|&i| streamed[i]).collect();
        assert_ne!(first, second);
        stream_selection(&equal, &records[1..], STREAM_DISTANCE, &mut order, &mut streamed);
        assert!(!streamed[0]);
    }

    #[test]
    fn cut_off_and_simple_techniques() {
        // a 90° horizontal opening angle (16:9): 600 / cos 45°
        let tan_min = 1.0 / ssx_bevy_core::camera::GAME_ASPECT;
        let cut = cut_off_depth(CUT_OFF, tan_min);
        assert!((cut - 600.0 * std::f32::consts::SQRT_2).abs() < 1e-3, "{cut}");
        assert_eq!(slot_state(5.0, 10.0, cut), Some((0, false)));
        assert_eq!(slot_state(5.0, 125.0, cut), Some((0, false)));
        assert_eq!(slot_state(0.5, 125.5, cut), Some((1, true)));
        assert_eq!(slot_state(0.1, cut - 1.0, cut), Some((2, true)));
        assert_eq!(slot_state(0.1, cut, cut), None);
        assert_eq!(slot_state(f32::NAN, 10.0, cut), None);
        // too small in view 0 (the kernel's 0.002): not drawn
        assert_eq!(slot_state(VIEW_MIN_METRIC, 10.0, cut), None);
        assert_eq!(slot_state(0.0021, 10.0, cut), Some((2, false)));
        // a NaN depth fails both compares: drawn, simple
        assert_eq!(slot_state(5.0, f32::NAN, cut), Some((0, true)));
    }

    #[test]
    fn the_view_distance_at_600_m_is_the_original() {
        let original = reach(600.0);
        assert_eq!(
            original,
            Reach { slots: CUT_OFF, stream: STREAM_DISTANCE, far: None, proxy_push: 600.0, proxy_clip: 480.0 }
        );
        // the proxy's push-back term as the shader takes it: gProxyOverlapBlend's 5, exactly
        assert_eq!(original.proxy_push / PROXY_BAND, 5.0);
        assert_eq!(
            reach(300.0),
            Reach { slots: 300.0, stream: 300.0, far: None, proxy_push: 300.0, proxy_clip: 180.0 }
        );
        let far = reach(2000.0);
        assert_eq!((far.slots, far.far, far.proxy_clip), (CUT_OFF, Some(2000.0), 480.0));
        assert!((far.stream - 2000.0).abs() < 1e-3, "{}", far.stream);
        // far detail: LOD 2 with the simple techniques to its cut-off, nothing too small
        assert_eq!(far_state(0.01, 1500.0, 2000.0), Some((2, true)));
        assert_eq!(far_state(0.01, 2000.0, 2000.0), None);
        assert_eq!(far_state(VIEW_MIN_METRIC, 100.0, 2000.0), None);
        assert_eq!(far_state(f32::NAN, 100.0, 2000.0), None);
    }

    fn cascade(min: [f32; 3], max: [f32; 3]) -> CascadeView {
        CascadeView::of_box(Mat3::IDENTITY, Vec3::from_array(min), Vec3::from_array(max))
    }

    #[test]
    fn a_cascade_tests_the_slots_box_against_its_box() {
        // the fitted box's z is the projection's negated depth range: light-view z from 10 to 20
        let c = cascade([-10.0, -10.0, -20.0], [10.0, 10.0, -10.0]);
        assert_eq!((c.min.z, c.max.z), (10.0, 20.0));
        let half = Vec3::splat(1.0);
        assert_eq!(c.containment(Vec3::new(0.0, 0.0, 15.0), half), Containment::Inside);
        assert_eq!(c.containment(Vec3::new(9.5, 0.0, 15.0), half), Containment::Intersecting);
        assert_eq!(c.containment(Vec3::new(11.5, 0.0, 15.0), half), Containment::Outside);
        assert_eq!(c.containment(Vec3::new(0.0, 0.0, 9.5), half), Containment::Intersecting);
        assert_eq!(c.containment(Vec3::new(0.0, 0.0, 21.5), half), Containment::Outside);
        // a rotated light view: the box's reach along each row
        let light = Mat3::from_rotation_z(std::f32::consts::FRAC_PI_4);
        let r = CascadeView { light, ..c };
        let corner_reach = std::f32::consts::SQRT_2;
        let at = |x: f32| light.inverse() * Vec3::new(x, 0.0, 15.0);
        assert_eq!(r.containment(at(10.0 - corner_reach - 0.01), half), Containment::Inside);
        assert_eq!(r.containment(at(10.0 + corner_reach + 0.01), half), Containment::Outside);
        // metric: r over half the smaller side; near depth from the world's origin along −z
        assert_eq!(cascade([0.0, 0.0, 0.0], [40.0, 20.0, 1.0]).metric(5.0), 0.5);
        assert_eq!(c.near_depth(Vec3::new(3.0, 4.0, -50.0), 2.0), 48.0);
    }

    #[test]
    fn a_cascade_skips_slots_inside_an_earlier_one() {
        use Containment::*;
        let cut = 800.0;
        let slot = |c, metric| (c, metric, 0.0);
        // inside cascade 1: cascades 2 and 3 skip it
        assert_eq!(
            cascade_lods(&[slot(Inside, 5.0), slot(Inside, 0.5), slot(Inside, 0.1)], cut),
            [Some(0), None, None]
        );
        // crossing cascade 1, inside 2: cascade 3 skips it
        assert_eq!(
            cascade_lods(&[slot(Intersecting, 5.0), slot(Inside, 0.5), slot(Inside, 0.1)], cut),
            [Some(0), Some(1), None]
        );
        assert_eq!(
            cascade_lods(&[slot(Outside, 5.0), slot(Intersecting, 0.5), slot(Inside, 0.1)], cut),
            [None, Some(1), Some(2)]
        );
        // from the cut-off on: none
        assert_eq!(cascade_lods(&[(Inside, 5.0, cut), slot(Outside, 0.5), slot(Outside, 0.1)], cut), [None; 3]);
        // too small for a cascade (0.02): outside
        let views = [cascade([-10.0, -10.0, -20.0], [10.0, 10.0, -10.0]); CASCADES];
        let tiny = cascade_slots(&views, Vec3::new(0.0, 0.0, 15.0), Vec3::splat(0.1), 0.1);
        assert!(tiny.iter().all(|s| s.0 == Outside));
        let big = cascade_slots(&views, Vec3::new(0.0, 0.0, 15.0), Vec3::splat(1.0), 1.0);
        assert!(big.iter().all(|s| s.0 == Inside));
    }
}
