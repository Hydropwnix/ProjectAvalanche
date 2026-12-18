use bevy::tasks::block_on;
use ssx_assets::port_options::{UiAntiAliasing, UiLevels};

use super::*;
use bevy::render::renderer::RenderAdapter;

fn card() -> (RenderAdapter, RenderDevice) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        flags: wgpu::InstanceFlags::default(),
        memory_budget_thresholds: Default::default(),
        display: None,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions { enable: true, ..Default::default() },
            ..Default::default()
        },
    });
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("noop adapter");
    let (device, _) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("noop device");
    (RenderAdapter::new(adapter), RenderDevice::from(device))
}

fn errors(device: &RenderDevice, make: impl FnOnce()) -> Option<String> {
    let scope = device.wgpu_device().push_error_scope(wgpu::ErrorFilter::Validation);
    make();
    block_on(scope.pop()).map(|e| e.to_string())
}

#[test]
fn a_level_is_offered_exactly_when_the_device_takes_its_targets() {
    let (adapter, device) = card();
    let offered = offered(&adapter, &device);
    assert_eq!(offered, UiLevels { x4: true, ..UiLevels::NONE });
    let size = UVec2::new(64, 36);
    for level in UiAntiAliasing::ALL {
        let refused = errors(&device, || drop(Targets::new(&device, size, level.samples())));
        assert_eq!(refused.is_none(), offered.offers(level), "{level}: {refused:?}");
        let drawn = offered.drawn(level).samples();
        assert_eq!(errors(&device, || drop(Targets::new(&device, size, drawn))), None, "{level}");
    }
}

#[test]
fn a_levels_pipelines_are_made_when_it_is_picked_and_drawn_once_compiled() {
    let (_, device) = card();
    let mut cache = PipelineCache::new(device.clone(), true);
    let mut assets = Assets::<Shader>::default();
    let [fill, post] = added_shaders().map(|s| assets.add(s));
    for (id, shader) in assets.iter() {
        cache.set_shader(id, shader.clone());
    }
    let count = |cache: &mut PipelineCache| {
        cache.process_queue();
        cache.process_queue();
        cache.pipelines().count()
    };
    let offered = UiLevels { x4: true, ..UiLevels::NONE };
    let mut p = UiPipelines::new(&device, &cache, &UiShaders { fill, post }, offered, UiAntiAliasing::Off);
    assert_eq!((count(&mut cache), p.samples()), (11, 1));
    p.follow(&cache, UiAntiAliasing::Off, None);
    assert_eq!((count(&mut cache), p.samples()), (11, 1));

    p.follow(&cache, UiAntiAliasing::X8, None);
    assert_eq!(p.samples(), 1, "not compiled yet: the level before goes on");
    let refused = errors(&device, || assert_eq!(count(&mut cache), 20));
    assert_eq!(refused, None);
    assert_eq!(cache.waiting_pipelines().count(), 0);
    p.follow(&cache, UiAntiAliasing::X8, None);
    assert_eq!(p.samples(), 4, "the nearest level the card has");

    for (level, samples) in [(UiAntiAliasing::Off, 1), (UiAntiAliasing::X2, 4), (UiAntiAliasing::Off, 1)] {
        p.follow(&cache, level, None);
        assert_eq!((count(&mut cache), p.samples()), (20, samples), "{level}");
    }
}
