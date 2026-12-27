//! One compute queue, a reusable command buffer and one coherent output buffer.
//! No window, rendering, device fallback or implicit choice between identical cards.
use super::{contest::Case, verify, MATCHES};
use anyhow::{bail, ensure, Context, Result};
use ash::vk;
use scopeguard::defer;
use std::ffi::CStr;
use std::path::PathBuf;
use std::time::Instant;

#[repr(C)]
#[derive(Clone, Copy)]
struct Outcome {
    margin: i64,
    error: u32,
    line: u32,
}
const BYTES: u64 = (MATCHES * std::mem::size_of::<Outcome>()) as u64;
const _: () = assert!(std::mem::size_of::<Outcome>() == 16);

// Match the complete output of the checker and emitter. A changed import,
// source line in a diagnostic or compiler helper must miss this cache.
#[cfg(feature = "prepare")]
fn prepared(glsl: &str) -> Option<&'static [u8]> {
    for (source, bytes) in [
        (
            include_str!(concat!(env!("OUT_DIR"), "/tables.glsl")),
            include_bytes!(concat!(env!("OUT_DIR"), "/tables.spv")).as_slice(),
        ),
        (
            include_str!(concat!(env!("OUT_DIR"), "/rules.glsl")),
            include_bytes!(concat!(env!("OUT_DIR"), "/rules.spv")).as_slice(),
        ),
        (
            include_str!(concat!(env!("OUT_DIR"), "/contest.glsl")),
            include_bytes!(concat!(env!("OUT_DIR"), "/contest.spv")).as_slice(),
        ),
    ] {
        if glsl == source {
            return Some(bytes);
        }
    }
    None
}

#[cfg(not(feature = "prepare"))]
fn prepared(_: &str) -> Option<&'static [u8]> {
    None
}

struct Card(Option<PathBuf>);

impl Card {
    fn open(name: &str) -> Result<Self> {
        if name == "cpu" {
            return Ok(Self(None));
        }
        ensure!(
            name.strip_prefix("card")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
            "choose a DRM card such as card0 or the software Vulkan device cpu"
        );
        let path = std::fs::canonicalize(format!("/sys/class/drm/{name}/device"))?;
        let card = Self(Some(path));
        card.idle()?;
        Ok(card)
    }

    fn idle(&self) -> Result<()> {
        let Some(path) = &self.0 else { return Ok(()) };
        let read = |name: &str| -> Result<u64> {
            let text = std::fs::read_to_string(path.join(name))
                .with_context(|| format!("cannot check {name} for this card"))?;
            Ok(text.trim().parse()?)
        };
        // The last sample can still include device initialization or a
        // completed batch. Wait for a fresh zero, never submit while busy.
        let mut busy = read("gpu_busy_percent")?;
        for _ in 0..4 {
            if busy == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            busy = read("gpu_busy_percent")?;
        }
        let used = read("mem_info_vram_used")?;
        let total = read("mem_info_vram_total")?;
        ensure!(
            busy == 0 && used < 512 << 20 && total.saturating_sub(used) >= 128 << 20,
            "card in use or low on memory ({busy}% busy, {used} of {total} bytes used), stopping"
        );
        Ok(())
    }

    unsafe fn choose(&self, instance: &ash::Instance) -> Result<vk::PhysicalDevice> {
        for physical in instance.enumerate_physical_devices()? {
            let Some(path) = &self.0 else {
                if instance.get_physical_device_properties(physical).device_type == vk::PhysicalDeviceType::CPU {
                    return Ok(physical);
                }
                continue;
            };
            let extensions = instance.enumerate_device_extension_properties(physical)?;
            if !extensions
                .iter()
                .any(|e| CStr::from_ptr(e.extension_name.as_ptr()) == ash::ext::pci_bus_info::NAME)
            {
                continue;
            }
            let mut pci = vk::PhysicalDevicePCIBusInfoPropertiesEXT::default();
            instance.get_physical_device_properties2(
                physical,
                &mut vk::PhysicalDeviceProperties2::default().push_next(&mut pci),
            );
            let id = format!(
                "{:04x}:{:02x}:{:02x}.{}",
                pci.pci_domain, pci.pci_bus, pci.pci_device, pci.pci_function
            );
            if path.ends_with(&id) {
                return Ok(physical);
            }
        }
        bail!("no matching Vulkan device (hardware selection requires VK_EXT_pci_bus_info)")
    }
}

// The first file starts a pipeline. Recheck every subsequent file before
// deciding whether only the push constants changed.
pub fn edits(name: &str, paths: impl Iterator<Item = String>) -> Result<()> {
    let mut edits = paths.map(|path| {
        let start = Instant::now();
        let tables = koob::compute::tables(&path).map_err(anyhow::Error::msg)?;
        Ok::<_, anyhow::Error>((start, path, tables))
    });
    let mut next = edits.next().context("expected --edits PATH ...")??;
    loop {
        let (mut start, mut path, mut tables) = next;
        let mut got = vec![0; MATCHES];
        let pending = with_pipeline(name, &tables.source, start, 128, |card, _, launch| {
            let mut kind = "new";
            loop {
                card.idle()?;
                let bytes = tables.values.map(i64::to_ne_bytes);
                launch(&mut got, 0, bytes.as_flattened())?;
                let elapsed = start.elapsed();
                verify_live(&path, &got)?;
                println!("Edit {path}, {kind} pipeline to readback {elapsed:.3?} checked");
                super::report(&got);
                let Some(edit) = edits.next().transpose()? else {
                    return Ok(None);
                };
                if edit.2.source != tables.source {
                    return Ok(Some(edit));
                }
                (start, path, tables.values) = (edit.0, edit.1, edit.2.values);
                kind = "retained";
            }
        })?;
        let Some(edit) = pending else { return Ok(()) };
        next = edit;
    }
}

fn verify_live(path: &str, got: &[i64]) -> Result<()> {
    let script = koob::Script::load(path).map_err(anyhow::Error::msg)?;
    let call = script.quick::<i64, i64>("runMatch").map_err(anyhow::Error::msg)?;
    for (i, &margin) in got.iter().enumerate() {
        let seed = (i + 1) as i64;
        let expected = call.call(seed).map_err(anyhow::Error::msg)?;
        ensure!(margin == expected, "seed {seed}: Vulkan {margin}, live {expected}");
    }
    Ok(())
}

pub fn run(path: &str, name: &str, time: bool, reference: Option<&[i64]>) -> Result<()> {
    let start = Instant::now();
    let glsl = koob::compute::shader(path).map_err(anyhow::Error::msg)?;
    with_pipeline(name, &glsl, start, 0, |card, device_name, launch| {
        let mut got = vec![0; MATCHES];

        let mut samples = Vec::new();
        for batch in 0..=if time { 51 } else { 0 } {
            card.idle()?;
            let begin = time.then(Instant::now);
            launch(&mut got, 0, &[])?;
            if let Some(begin) = begin {
                if batch == 0 {
                    println!(
                        "Vulkan source to first readback {:.2} ms",
                        start.elapsed().as_secs_f64() * 1e3
                    );
                } else {
                    samples.push(begin.elapsed());
                }
            }
            if let Some(expected) = reference {
                verify("Vulkan", &got, expected);
            } else {
                verify_live(path, &got)?;
                super::report(&got);
            }
        }
        println!("Vulkan {device_name} checked all {MATCHES} margins");
        if time {
            samples.sort();
            println!(
                "Vulkan submit through readback median {:.1} us",
                samples[25].as_secs_f64() * 1e6
            );
        }
        Ok(())
    })
}

pub fn contests(
    name: &str,
    cases: &[Case],
    references: &[Vec<i64>],
    batches: usize,
    slice: Option<usize>,
) -> Result<()> {
    let start = Instant::now();
    let glsl = koob::compute::tournament(super::CONTEST).map_err(anyhow::Error::msg)?;
    with_pipeline(name, &glsl, start, 20, |card, _, launch| {
        for (index, (&case, expected)) in cases.iter().zip(references).enumerate() {
            // A fixed work budget can leave very few groups on wide cases.
            // Allow a controlled comparison with a different number of seeds.
            let default = MATCHES.min((400_000_000 / (case.ticks * case.units)) as usize);
            let size = slice.unwrap_or(default).min(case.count);
            println!(
                "Vulkan {} submissions per batch, up to {size} seeds each",
                case.count.div_ceil(size)
            );
            let mut got = vec![0; case.count];
            for batch in 0..batches {
                let cold = index == 0 && batch == 0;
                let begin = if cold { start } else { Instant::now() };
                let mut submitted = std::time::Duration::ZERO;
                for (i, out) in got.chunks_mut(size).enumerate() {
                    card.idle()?;
                    let base = case.offset as usize + i * size;
                    let params = [base as u32, out.len() as u32, case.ticks, case.units, case.bonus];
                    let submit = Instant::now();
                    let bytes = params.map(u32::to_ne_bytes);
                    launch(out, base, bytes.as_flattened())?;
                    submitted += submit.elapsed();
                }
                let elapsed = begin.elapsed();
                super::verify_range("Vulkan", &got, expected, case.offset as usize);
                let kind = if cold { "source" } else { "retained" };
                println!("Vulkan {case:?} {kind} {elapsed:.3?} including waits, dispatches {submitted:.3?}, checked");
            }
        }
        Ok(())
    })
}

fn with_pipeline<T>(
    name: &str,
    glsl: &str,
    check: Instant,
    push_size: u32,
    batches: impl FnOnce(&Card, &str, &mut Launch<'_>) -> Result<T>,
) -> Result<T> {
    let checked = check.elapsed();
    let card = Card::open(name)?;
    let embedded = prepared(glsl);
    card.idle()?;
    std::thread::scope(|scope| {
        let compile = embedded.is_none().then(|| {
            scope.spawn(|| {
                let start = Instant::now();
                let bytes = super::spirv::compile(glsl)?;
                Ok::<_, anyhow::Error>((bytes, start.elapsed()))
            })
        });
        let setup = Instant::now();
        // Only load the validated output of our compiler. The loader outlives
        // every handle. Guards release each resource before its parent.
        unsafe {
            let entry = ash::Entry::load()?;
            let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
            let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None)?;
            defer! { instance.destroy_instance(None); }
            let physical = card.choose(&instance)?;
            let props = instance.get_physical_device_properties(physical);
            let device_name = CStr::from_ptr(props.device_name.as_ptr()).to_string_lossy();
            println!(
                "Vulkan {name} {device_name}, API {}.{}.{}, driver version {:#x}, vendor:device {:04x}:{:04x}",
                vk::api_version_major(props.api_version),
                vk::api_version_minor(props.api_version),
                vk::api_version_patch(props.api_version),
                props.driver_version,
                props.vendor_id,
                props.device_id,
            );
            // This application requests Vulkan 1.1. Query the optional extension
            // only if the driver advertises it, even with a newer device API.
            if instance
                .enumerate_device_extension_properties(physical)?
                .iter()
                .any(|e| CStr::from_ptr(e.extension_name.as_ptr()) == ash::khr::driver_properties::NAME)
            {
                let mut driver = vk::PhysicalDeviceDriverProperties::default();
                instance.get_physical_device_properties2(
                    physical,
                    &mut vk::PhysicalDeviceProperties2::default().push_next(&mut driver),
                );
                let v = driver.conformance_version;
                println!(
                    "Vulkan driver {} ({}), reported CTS {}.{}.{}.{}",
                    CStr::from_ptr(driver.driver_name.as_ptr()).to_string_lossy(),
                    CStr::from_ptr(driver.driver_info.as_ptr()).to_string_lossy(),
                    v.major,
                    v.minor,
                    v.subminor,
                    v.patch,
                );
            }
            ensure!(props.api_version >= vk::API_VERSION_1_1, "Vulkan 1.1 required");
            ensure!(
                instance.get_physical_device_features(physical).shader_int64 != 0,
                "{device_name} lacks shaderInt64, cannot preserve Koob ints"
            );
            let family = instance
                .get_physical_device_queue_family_properties(physical)
                .iter()
                .position(|q| q.queue_flags.contains(vk::QueueFlags::COMPUTE))
                .context("no compute queue")? as u32;
            let queues = [vk::DeviceQueueCreateInfo::default()
                .queue_family_index(family)
                .queue_priorities(&[1.0])];
            let features = vk::PhysicalDeviceFeatures::default().shader_int64(true);
            let info = vk::DeviceCreateInfo::default()
                .queue_create_infos(&queues)
                .enabled_features(&features);
            let device = instance.create_device(physical, &info, None)?;
            defer! { device.destroy_device(None); }
            let memory = instance.get_physical_device_memory_properties(physical);
            let device_time = setup.elapsed();
            let (bytes, compile_time) = if let Some(worker) = compile {
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("shader compiler thread failed"))??
            } else {
                (embedded.unwrap().to_vec(), std::time::Duration::ZERO)
            };
            let code = ash::util::read_spv(&mut std::io::Cursor::new(bytes))?;
            let path = if embedded.is_some() { "embedded" } else { "compiled" };
            let pipeline = Instant::now();
            dispatch(&device, family, &memory, &code, push_size, |launch| {
                println!("Shader {path}, check {checked:.3?}, compile and validate {compile_time:.3?} overlapping device {device_time:.3?}, pipeline and buffers {:.3?}", pipeline.elapsed());
                batches(&card, &device_name, launch)
            })
        }
    })
}

type Launch<'a> = dyn FnMut(&mut [i64], usize, &[u8]) -> Result<()> + 'a;

// The command buffer is only resubmitted after its fence has signalled.
// No references into the mapped range survive a launch.
unsafe fn dispatch<T>(
    d: &ash::Device,
    family: u32,
    memory: &vk::PhysicalDeviceMemoryProperties,
    code: &[u32],
    push_size: u32,
    batches: impl FnOnce(&mut Launch<'_>) -> Result<T>,
) -> Result<T> {
    let queue = d.get_device_queue(family, 0);
    let info = vk::BufferCreateInfo::default()
        .size(BYTES)
        .usage(vk::BufferUsageFlags::STORAGE_BUFFER);
    let buffer = d.create_buffer(&info, None)?;
    defer! { d.destroy_buffer(buffer, None); }
    let req = d.get_buffer_memory_requirements(buffer);
    ensure!(req.size <= 16 << 20, "unexpectedly large output allocation");
    let flags = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
    let ty = (0..memory.memory_type_count)
        .filter(|&i| req.memory_type_bits & (1 << i) != 0)
        .filter(|&i| memory.memory_types[i as usize].property_flags.contains(flags))
        .max_by_key(|&i| {
            memory.memory_types[i as usize]
                .property_flags
                .contains(vk::MemoryPropertyFlags::HOST_CACHED)
        })
        .context("no compatible coherent host-visible storage memory")?;
    let alloc = vk::MemoryAllocateInfo::default()
        .memory_type_index(ty)
        .allocation_size(req.size);
    let storage = d.allocate_memory(&alloc, None)?;
    defer! { d.free_memory(storage, None); }
    d.bind_buffer_memory(buffer, storage, 0)?;
    let mapped = d
        .map_memory(storage, 0, BYTES, vk::MemoryMapFlags::empty())?
        .cast::<Outcome>();
    defer! { d.unmap_memory(storage); }

    let kind = vk::DescriptorType::STORAGE_BUFFER;
    let bindings = [vk::DescriptorSetLayoutBinding::default()
        .descriptor_type(kind)
        .descriptor_count(1)
        .stage_flags(vk::ShaderStageFlags::COMPUTE)];
    let layout =
        d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None)?;
    defer! { d.destroy_descriptor_set_layout(layout, None); }
    let layouts = [layout];
    let sizes = [vk::DescriptorPoolSize {
        ty: kind,
        descriptor_count: 1,
    }];
    let pool = d.create_descriptor_pool(
        &vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&sizes),
        None,
    )?;
    defer! { d.destroy_descriptor_pool(pool, None); }
    let set = d.allocate_descriptor_sets(
        &vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&layouts),
    )?[0];
    let buffers = [vk::DescriptorBufferInfo::default().buffer(buffer).range(BYTES)];
    d.update_descriptor_sets(
        &[vk::WriteDescriptorSet::default()
            .dst_set(set)
            .descriptor_type(kind)
            .buffer_info(&buffers)],
        &[],
    );

    let range = [vk::PushConstantRange::default()
        .stage_flags(vk::ShaderStageFlags::COMPUTE)
        .size(push_size)];
    let mut pipeline_info = vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts);
    if push_size > 0 {
        pipeline_info = pipeline_info.push_constant_ranges(&range);
    }
    let pipeline_layout = d.create_pipeline_layout(&pipeline_info, None)?;
    defer! { d.destroy_pipeline_layout(pipeline_layout, None); }
    let module = d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(code), None)?;
    defer! { d.destroy_shader_module(module, None); }
    let stage = vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::COMPUTE)
        .module(module)
        .name(c"main");
    let pipeline_info = vk::ComputePipelineCreateInfo::default()
        .stage(stage)
        .layout(pipeline_layout);
    let pipeline = d
        .create_compute_pipelines(vk::PipelineCache::null(), &[pipeline_info], None)
        .map_err(|(_, e)| e)?[0];
    defer! { d.destroy_pipeline(pipeline, None); }

    let commands = d.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family), None)?;
    defer! { d.destroy_command_pool(commands, None); }
    let cmd = d.allocate_command_buffers(
        &vk::CommandBufferAllocateInfo::default()
            .command_pool(commands)
            .command_buffer_count(1)
            .level(vk::CommandBufferLevel::PRIMARY),
    )?[0];
    let record = |count: usize, params: &[u8]| -> Result<()> {
        d.begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default())?;
        let compute = vk::PipelineBindPoint::COMPUTE;
        d.cmd_bind_pipeline(cmd, compute, pipeline);
        d.cmd_bind_descriptor_sets(cmd, compute, pipeline_layout, 0, &[set], &[]);
        if !params.is_empty() {
            d.cmd_push_constants(cmd, pipeline_layout, vk::ShaderStageFlags::COMPUTE, 0, params);
        }
        d.cmd_dispatch(cmd, count.div_ceil(64) as u32, 1, 1);
        let barrier = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_WRITE)
            .dst_access_mask(vk::AccessFlags::HOST_READ);
        d.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::COMPUTE_SHADER,
            vk::PipelineStageFlags::HOST,
            vk::DependencyFlags::empty(),
            &[barrier],
            &[],
            &[],
        );
        d.end_command_buffer(cmd)?;
        Ok(())
    };
    if push_size == 0 {
        record(MATCHES, &[])?;
    }
    let fence = d.create_fence(&vk::FenceCreateInfo::default(), None)?;
    defer! { d.destroy_fence(fence, None); }
    let list = [cmd];
    let submit = [vk::SubmitInfo::default().command_buffers(&list)];
    batches(&mut |out, base, params| {
        ensure!(out.len() <= MATCHES && !out.is_empty(), "invalid output size");
        ensure!(params.len() == push_size as usize, "incompatible pipeline");
        if push_size > 0 {
            d.reset_command_pool(commands, vk::CommandPoolResetFlags::empty())?;
            record(out.len(), params)?;
        } else {
            ensure!(out.len() == MATCHES, "expected the full batch");
        }
        // After the previous fence, invalidate every error slot. An unwritten
        // record must fail even when two consecutive runs use identical seeds.
        mapped.write_bytes(0xff, out.len());
        d.reset_fences(&[fence])?;
        d.queue_submit(queue, &submit, fence)?;
        d.wait_for_fences(&[fence], true, u64::MAX)?;
        let records = std::slice::from_raw_parts(mapped, out.len());
        for (i, (record, value)) in records.iter().zip(out).enumerate() {
            if record.error != 0 {
                let why = match record.error {
                    1 => "index outside fixed list",
                    2 => "integer overflow",
                    3 => "remainder by zero",
                    4 => "division by zero",
                    5 => "match bounds exceeded",
                    _ => "missing or invalid output",
                };
                bail!("compute seed {} line {}: {why}", base + i + 1, record.line);
            }
            *value = record.margin;
        }
        Ok(())
    })
}

#[cfg(all(test, feature = "prepare"))]
#[test]
fn prepared_code_requires_the_exact_shader() {
    for glsl in [
        koob::compute::shader(super::RULES).unwrap(),
        koob::compute::tables(super::RULES).unwrap().source,
        koob::compute::tournament(super::CONTEST).unwrap(),
    ] {
        assert!(prepared(&glsl).is_some());
        let edited = glsl.replace("1L", "2L");
        assert_ne!(edited, glsl);
        assert!(prepared(&edited).is_none());
    }
}
