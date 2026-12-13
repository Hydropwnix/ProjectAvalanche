use ssx_formats::attrib::fnv1;

use crate::events::UiDropRecord;

pub const TEMPLATE: u32 = 0xAF44_F70D;

pub const DROP_TYPE: i32 = 2;

pub const POOL: usize = 1024;

pub const NAME_PREFIX_BYTES: usize = 0x36;

pub fn name(title: &[u8], counter: u32) -> Vec<u8> {
    let mut out: Vec<u8> = b"QS_".iter().chain(title).copied().take(NAME_PREFIX_BYTES).collect();
    out.push(b'_');
    out.extend(format!("{counter:08x}").bytes());
    out
}

// PORT(choice): the counter counts the quick-select drops alone, from 1 for the session. On the console the process
// counter 0x8385089C is shared by every run-time collection FUN_83140BB8 names — the equipment descriptions
// (FUN_82932248 from FUN_82933760, vtable entry 0x82109CCC), FUN_82EACD70 (from 0x82413220 and 0x824160E0), the
// vtable method 0x83142250, the clones of FUN_83143330 (from 0x82FFF770 … 0x83000200) — so its value at the QuickTrack
// is the count of whatever the session made before; the port makes none of those collections (it keeps no run-time
// vault records), and its keys are the console's of a session that made none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counter(pub u32);

impl Default for Counter {
    fn default() -> Self {
        Counter(1)
    }
}

impl Counter {
    pub fn key(&mut self, title: &[u8], taken: impl Fn(u32) -> bool) -> u32 {
        loop {
            let n = self.0;
            self.0 = self.0.wrapping_add(1);
            let key = fnv1(&name(title, n));
            if !taken(key) {
                return key;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct QuickSelectDrop {
    pub key: u32,
    pub ge_drop: u32,
}

impl QuickSelectDrop {
    pub fn record(&self, template: &UiDropRecord) -> UiDropRecord {
        UiDropRecord {
            name: format!("{:08x}", self.key),
            key: self.key,
            drop_key: self.ge_drop,
            kind: DROP_TYPE,
            ..template.clone()
        }
    }
}

pub fn ge_drop_order(class_order: &[u32], title: impl Fn(u32) -> Vec<u8>) -> Vec<u32> {
    let mut v: Vec<(u32, Vec<u8>)> = class_order.iter().take(POOL).map(|&k| (k, title(k))).collect();
    eastl_sort(&mut v, |a, b| a.1 < b.1);
    v.into_iter().map(|(k, _)| k).collect()
}

pub fn eastl_sort<T: Clone>(v: &mut [T], less: impl Fn(&T, &T) -> bool) {
    let n = v.len();
    if n == 0 {
        return;
    }
    let bits = usize::BITS - n.leading_zeros();
    let depth = (bits as usize) * 2 - 2;
    quick_sort_impl(v, 0, n, depth, &less);
    if n > THRESHOLD {
        insertion_sort(v, 0, THRESHOLD, &less);
        unguarded_insertion_sort(v, THRESHOLD, n, &less);
    } else {
        insertion_sort(v, 0, n, &less);
    }
}

const THRESHOLD: usize = 28;

fn quick_sort_impl<T: Clone>(
    v: &mut [T],
    first: usize,
    mut last: usize,
    mut depth: usize,
    less: &impl Fn(&T, &T) -> bool,
) {
    while last - first > THRESHOLD && depth > 0 {
        let mid = first + (last - first) / 2;
        let pivot = median(&v[first], &v[mid], &v[last - 1], less).clone();
        let pos = partition(v, first, last, &pivot, less);
        depth -= 1;
        quick_sort_impl(v, pos, last, depth, less);
        last = pos;
    }
    if depth == 0 {
        heap_sort(v, first, last, less);
    }
}

fn median<'a, T>(a: &'a T, b: &'a T, c: &'a T, less: &impl Fn(&T, &T) -> bool) -> &'a T {
    if less(a, b) {
        if less(b, c) {
            b
        } else if less(a, c) {
            c
        } else {
            a
        }
    } else if less(a, c) {
        a
    } else if less(b, c) {
        c
    } else {
        b
    }
}

fn partition<T>(v: &mut [T], mut first: usize, mut last: usize, pivot: &T, less: &impl Fn(&T, &T) -> bool) -> usize {
    loop {
        while less(&v[first], pivot) {
            first += 1;
        }
        last -= 1;
        while less(pivot, &v[last]) {
            last -= 1;
        }
        if first >= last {
            return first;
        }
        v.swap(first, last);
        first += 1;
    }
}

fn insertion_sort<T: Clone>(v: &mut [T], first: usize, last: usize, less: &impl Fn(&T, &T) -> bool) {
    for i in first + 1..last {
        let value = v[i].clone();
        let mut j = i;
        while j != first && less(&value, &v[j - 1]) {
            v[j] = v[j - 1].clone();
            j -= 1;
        }
        v[j] = value;
    }
}

fn unguarded_insertion_sort<T: Clone>(v: &mut [T], first: usize, last: usize, less: &impl Fn(&T, &T) -> bool) {
    for i in first..last {
        let value = v[i].clone();
        let mut j = i;
        while j > 0 && less(&value, &v[j - 1]) {
            v[j] = v[j - 1].clone();
            j -= 1;
        }
        v[j] = value;
    }
}

fn heap_sort<T: Clone>(v: &mut [T], first: usize, last: usize, less: &impl Fn(&T, &T) -> bool) {
    let h = &mut v[first..last];
    let n = h.len();
    if n >= 2 {
        let mut parent = (n - 2) / 2 + 1;
        loop {
            parent -= 1;
            let value = h[parent].clone();
            adjust_heap(h, parent, n, parent, value, less);
            if parent == 0 {
                break;
            }
        }
    }
    let mut end = n;
    while end > 1 {
        let bottom = h[end - 1].clone();
        h[end - 1] = h[0].clone();
        adjust_heap(h, 0, end - 1, 0, bottom, less);
        end -= 1;
    }
}

fn adjust_heap<T: Clone>(
    h: &mut [T],
    top: usize,
    size: usize,
    mut pos: usize,
    value: T,
    less: &impl Fn(&T, &T) -> bool,
) {
    let mut child = 2 * pos + 2;
    while child < size {
        if less(&h[child], &h[child - 1]) {
            child -= 1;
        }
        h[pos] = h[child].clone();
        pos = child;
        child = 2 * child + 2;
    }
    if child == size {
        h[pos] = h[child - 1].clone();
        pos = child - 1;
    }
    while pos > top {
        let parent = (pos - 1) / 2;
        if !less(&h[parent], &value) {
            break;
        }
        h[pos] = h[parent].clone();
        pos = parent;
    }
    h[pos] = value;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_cut_before_the_counter() {
        assert_eq!(name(b"TXT_NM_DRP_ALPS_1_1", 1), b"QS_TXT_NM_DRP_ALPS_1_1_00000001");
        let long = [b'A'; 80];
        let n = name(&long, 0xBEEF);
        assert_eq!(n.len(), NAME_PREFIX_BYTES + 9);
        assert!(n.starts_with(b"QS_AAA") && n.ends_with(b"_0000beef"));
        assert_eq!(name(b"", 0), b"QS__00000000");
    }

    #[test]
    fn a_taken_key_takes_the_next_counter() {
        let first = fnv1(b"QS_T_00000001");
        let mut c = Counter::default();
        assert_eq!(c.key(b"T", |_| false), first);
        assert_eq!(c, Counter(2));
        let mut c = Counter::default();
        let k = c.key(b"T", |k| k == first);
        assert_eq!((k, c), (fnv1(b"QS_T_00000002"), Counter(3)));
    }

    #[test]
    fn the_sort_sorts() {
        for n in [0usize, 1, 2, 5, 28, 29, 30, 64, 205, 1024, 1500] {
            let mut v: Vec<u32> = (0..n as u32).map(|i| i.wrapping_mul(2_654_435_761) % 997).collect();
            let mut want = v.clone();
            want.sort_unstable();
            eastl_sort(&mut v, |a, b| a < b);
            assert_eq!(v, want, "{n} elements");
        }
        let mut v = vec![(1, 'a'), (0, 'b'), (1, 'c'), (0, 'd')];
        eastl_sort(&mut v, |a, b| a.0 < b.0);
        assert_eq!(v, [(0, 'b'), (0, 'd'), (1, 'a'), (1, 'c')]);
    }

    #[test]
    fn the_heap_sort_sorts() {
        let mut v: Vec<u32> = (0..100).map(|i: u32| i.wrapping_mul(40_503) % 101).collect();
        let mut want = v.clone();
        want.sort_unstable();
        heap_sort(&mut v, 0, 100, &|a: &u32, b: &u32| a < b);
        assert_eq!(v, want);
    }

    #[test]
    fn the_ge_drops_are_capped_and_sorted_by_title() {
        let keys: Vec<u32> = (0..1100).collect();
        let order = ge_drop_order(&keys, |k| format!("T{:04}", 2000 - k).into_bytes());
        assert_eq!(order.len(), POOL);
        assert_eq!((order[0], order[POOL - 1]), (1023, 0));
    }

    #[test]
    fn the_clone_keeps_the_templates_fields() {
        let t = UiDropRecord {
            name: String::new(),
            key: TEMPLATE,
            drop_key: 0,
            event_type: Some(crate::events::EventType::TrickScore),
            scripts: vec!["eventtype_trick.lua".into()],
            avalanche_scripts: Vec::new(),
            required_equipment: Vec::new(),
            forced: [0; 6],
            slot_counts: None,
            title: None,
            body: None,
            parameter: 0,
            kind: -1,
            places: None,
            goal: None,
        };
        let r = QuickSelectDrop { key: 0x1234_5678, ge_drop: 0xAEA2_72AC }.record(&t);
        assert_eq!((r.name.as_str(), r.key, r.drop_key, r.kind), ("12345678", 0x1234_5678, 0xAEA2_72AC, DROP_TYPE));
        assert_eq!((r.event_type, r.scripts), (t.event_type, t.scripts));
    }
}
