use std::{
    any::type_name,
    io::Write,
};

use anyhow::{Context, Result};
use bytemuck::cast_slice;
use pollster::block_on;
use rand::Rng;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Settings {
    num_pairs: u32,
    offset: u32,
}

impl Settings {
    pub fn new(num_pairs: u32, offset: u32) -> Self {
        Self {
            num_pairs,
            offset,
        }
    }
}

fn main() -> Result<()> {
    block_on(run())
}

async fn run() -> Result<()> {
    let instance = wgpu::Instance::new(&Default::default());
    let adapter = instance
        .request_adapter(&Default::default())
        .await
        .with_context(|| "Unable to require WGPU adapter")?;
    let (device, queue) = adapter.request_device(&Default::default()).await?;

    let module = device.create_shader_module(wgpu::include_wgsl!("sort.wgsl"));
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("Even-Odd Sort"),
        layout: None, // Implied from shader,
        module: &module,
        entry_point: Some("even_odd_sort"),
        cache: None,
        compilation_options: Default::default(),
    });

    let count: u32 = 130;
    let mut rng = rand::thread_rng();
    let mut data = (0..count).map(|_| {
        rng.gen_range(0..255u32)
    }).collect::<Vec<_>>();

    let data_buffer = buffer_from_slice(&device, false, &data);
    let staging_buffer = create_staging_buffer::<u32>(&device, data.len() as _);

    let even_settings_buffer =
        buffer_from_slice(&device, true, &[Settings::new(data.len() as u32 / 2, 1)]);

    // Maybe look into dynamic offsets?
    let odd_settings_buffer =
        buffer_from_slice(&device, true, &[Settings::new(data.len() as u32 / 2, 0)]);

    let even_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Even BindGroup"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: data_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: even_settings_buffer.as_entire_binding(),
            },
        ],
    });

    let odd_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Odd BindGroup"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: data_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: odd_settings_buffer.as_entire_binding(),
            },
        ],
    });

    // Sort the data
    let mut passes = Vec::new();
    let num_work_groups = (data.len() as u32 / 64).max(1);
    for _ in 0..(data.len() / 2) {
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Sort Pass"),
            timestamp_writes: None,
        });

        pass.set_pipeline(&pipeline);

        // Odd
        pass.set_bind_group(0, &odd_bind_group, &[]);
        pass.dispatch_workgroups(num_work_groups, 1, 1);

        // Even
        pass.set_bind_group(0, &even_bind_group, &[]);
        pass.dispatch_workgroups(num_work_groups, 1, 1);

        drop(pass);

        encoder.copy_buffer_to_buffer(
            &data_buffer,
            0,
            &staging_buffer,
            0,
            data_buffer.size(),
        );

        queue.submit([encoder.finish()]);

        {
            let buffer_slice = staging_buffer.slice(..);
            let (sender, receiver) = flume::bounded(1);
            buffer_slice.map_async(wgpu::MapMode::Read, move |r| sender.send(r).unwrap());
            device.poll(wgpu::PollType::Wait).unwrap();
            receiver.recv_async().await.unwrap().unwrap();

            let bytes = buffer_slice.get_mapped_range();
            let output = bytemuck::cast_slice::<u8, u32>(&bytes[..]);
            passes.push(output.to_vec());
        }

        staging_buffer.unmap();
    }

    let mut output_file = std::fs::File::create("output.txt")?;
    writeln!(output_file, "before: {:?}", data)?;

    data.sort();
    assert_eq!(&data, passes.last().unwrap());

    for (i, pass) in passes.drain(..).enumerate() {
        writeln!(output_file, "{i:04}: {pass:?}")?;
    }


    Ok(())
}

fn buffer_from_slice<T: bytemuck::Pod + bytemuck::Zeroable>(
    device: &wgpu::Device,
    is_uniform: bool,
    data: &[T],
) -> wgpu::Buffer {
    let label = format!("[{}; {}]", type_name::<T>(), data.len());
    let contents = cast_slice(data);
    buffer_from_bytes(device, label, is_uniform, contents)
}

fn buffer_from_bytes(
    device: &wgpu::Device,
    label: String,
    is_uniform: bool,
    contents: &[u8],
) -> wgpu::Buffer {
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(&label),
        contents,
        usage: wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC
            | if is_uniform {
                wgpu::BufferUsages::UNIFORM
            } else {
                wgpu::BufferUsages::STORAGE
            },
    });

    buffer
}

fn create_staging_buffer<T>(device: &wgpu::Device, count: u64) -> wgpu::Buffer {
    let size = std::mem::size_of::<T>() as u64 * count;
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(&format!("[{}; {}]", type_name::<T>(), count)),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    })
}

// fn time_it<T>(f: impl FnOnce() -> T) -> (Duration, T) {
//     let start_time = Instant::now();
//     let data = f();
//     (start_time.elapsed(), data)
// }
