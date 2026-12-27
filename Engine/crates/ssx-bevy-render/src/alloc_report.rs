use std::cmp::Reverse;

use bevy::prelude::*;
use bevy::render::renderer::{RenderDevice, render_system};
use bevy::render::{Render, RenderApp, RenderSystems};

// PORT(choice): a test option of the port (`SSX_GPU_ALLOC_LOG=1`): after each frame's submission the allocator's
// report is read and, when its reserved bytes changed, logged with every block's size and use and its largest
// allocations by label, so a step in the process's GPU memory is traced to what made it; without the option nothing
// is read. wgpu's allocator is the port's renderer; the console had none.
const OPTION: &str = "SSX_GPU_ALLOC_LOG";

const NAMED: usize = 6;

pub struct AllocReportPlugin;

impl Plugin for AllocReportPlugin {
    fn build(&self, app: &mut App) {
        if !std::env::var(OPTION).is_ok_and(|v| v == "1") {
            return;
        }
        let Some(render) = app.get_sub_app_mut(RenderApp) else { return };
        render.add_systems(Render, report.after(render_system).in_set(RenderSystems::Render));
    }
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn lines(r: &wgpu::AllocatorReport, frame: u64, before: Option<u64>) -> Vec<String> {
    let change = before.map_or_else(
        || "the first report".to_string(),
        |b| format!("{:+.1} MiB", mib(r.total_reserved_bytes) - mib(b)),
    );
    let mut out = vec![format!(
        "gpu allocator (render frame {frame}): {} blocks, {:.1} MiB reserved ({change}), {:.1} MiB in {} allocations",
        r.blocks.len(),
        mib(r.total_reserved_bytes),
        mib(r.total_allocated_bytes),
        r.allocations.len()
    )];
    for (i, block) in r.blocks.iter().enumerate() {
        let placed = r.allocations.get(block.allocations.clone()).unwrap_or_default();
        let used: u64 = placed.iter().map(|a| a.size).sum();
        let mut largest: Vec<&wgpu::wgt::AllocationReport> = placed.iter().collect();
        largest.sort_by_key(|a| Reverse(a.size));
        let named: Vec<String> =
            largest.iter().take(NAMED).map(|a| format!("{:?} {:.2} MiB", a.name, mib(a.size))).collect();
        out.push(format!(
            "  block {i}: {:.1} MiB, {:.1} MiB in {} allocations: {}",
            mib(block.size),
            mib(used),
            placed.len(),
            named.join("; ")
        ));
    }
    out
}

fn report(device: Res<RenderDevice>, mut last: Local<Option<u64>>, mut frame: Local<u64>) {
    *frame += 1;
    let Some(r) = device.wgpu_device().generate_allocator_report() else { return };
    if *last == Some(r.total_reserved_bytes) {
        return;
    }
    let before = last.replace(r.total_reserved_bytes);
    for line in lines(&r, *frame, before) {
        info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_names_each_blocks_largest_allocations_and_the_change() {
        let alloc = |name: &str, size| wgpu::wgt::AllocationReport { name: name.into(), offset: 0, size };
        let r = wgpu::AllocatorReport {
            allocations: vec![alloc("a", 1 << 20), alloc("b", 3 << 20), alloc("c", 64 << 20)],
            blocks: vec![
                wgpu::wgt::MemoryBlockReport { size: 64 << 20, allocations: 0..2 },
                wgpu::wgt::MemoryBlockReport { size: 64 << 20, allocations: 2..3 },
                wgpu::wgt::MemoryBlockReport { size: 4 << 20, allocations: 3..9 },
            ],
            total_allocated_bytes: 68 << 20,
            total_reserved_bytes: 132 << 20,
        };
        let l = lines(&r, 7, Some(4 << 20));
        assert_eq!(
            l[0],
            "gpu allocator (render frame 7): 3 blocks, 132.0 MiB reserved (+128.0 MiB), 68.0 MiB in 3 allocations"
        );
        assert_eq!(l[1], "  block 0: 64.0 MiB, 4.0 MiB in 2 allocations: \"b\" 3.00 MiB; \"a\" 1.00 MiB");
        assert_eq!(l[2], "  block 1: 64.0 MiB, 64.0 MiB in 1 allocations: \"c\" 64.00 MiB");
        assert_eq!(l[3], "  block 2: 4.0 MiB, 0.0 MiB in 0 allocations: ");
        assert!(lines(&r, 1, None)[0].contains("(the first report)"));
    }
}
