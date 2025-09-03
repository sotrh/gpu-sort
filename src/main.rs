use std::{any::type_name, borrow::Cow, io::Write};

use anyhow::{Context, Result};
use bytemuck::cast_slice;
use pollster::block_on;
use rand::Rng;
use wgpu::util::DeviceExt;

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

    let count: u32 = 64 * 8;

    let mut rng = rand::thread_rng();
    let mut data = (0..count).map(|_| {
        rng.gen_range(0..count)
    }).collect::<Vec<_>>();
    // let mut data = (0..count).rev().collect::<Vec<_>>();

    let num_passes = data.len() / 2 + data.len() % 2;

    let data_buffer = buffer_from_slice(&device, false, &data);
    let staging_buffer = create_staging_buffer::<u32>(&device, (data.len() * num_passes) as _);

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Odd BindGroup"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: data_buffer.as_entire_binding(),
        }],
    });

    // Sort the data
    let mut passes = Vec::new();
    let num_work_groups = (data.len() / 128) as u32 + (data.len() % 128 > 0) as u32;

    let mut encoder = device.create_command_encoder(&Default::default());

    for i in 0..num_passes {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Sort Pass"),
            timestamp_writes: None,
        });

        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(num_work_groups, 1, 1);

        drop(pass);

        encoder.copy_buffer_to_buffer(
            &data_buffer,
            0,
            &staging_buffer,
            i as u64 * data_buffer.size(),
            data_buffer.size(),
        );
    }

    queue.submit([encoder.finish()]);

    passes.push(data.clone());

    {
        let buffer_slice = staging_buffer.slice(..);
        let (sender, receiver) = flume::bounded(1);
        buffer_slice.map_async(wgpu::MapMode::Read, move |r| sender.send(r).unwrap());
        device.poll(wgpu::PollType::Wait).unwrap();
        receiver.recv_async().await.unwrap().unwrap();

        let bytes = buffer_slice.get_mapped_range();
        let output = bytemuck::cast_slice::<u8, u32>(&bytes[..]);

        for chunk in output.chunks(data.len()) {
            passes.push(chunk.to_vec());
        }
    }

    staging_buffer.unmap();

    save_gif(&passes)?;
    save_csv(&passes)?;

    data.sort();
    assert_eq!(&data, passes.last().unwrap());

    println!("Success!");

    Ok(())
}

fn save_gif(passes: &[Vec<u32>]) -> anyhow::Result<()> {
    let color_map = &[0xFF, 0xFF, 0xFF, 0, 0, 0];
    let size = passes[0].len() as u16;

    let mut image = std::fs::File::create("output.gif")?;
    let mut encoder = gif::Encoder::new(&mut image, size, size, color_map)?;

    encoder.set_repeat(gif::Repeat::Infinite)?;

    let mut buffer = vec![0u8; size as usize * size as usize];
    for pass in passes {

        for y in 0..pass.len() {
            for x in 0..pass.len() {
                let i = x + y * pass.len();
                buffer[i] = (pass[pass.len() - 1 - x] > y as u32) as u8;
            }
        }

        let mut frame = gif::Frame::default();
        frame.width = size;
        frame.height = size;
        frame.buffer = Cow::Borrowed(&buffer);
        encoder.write_frame(&frame)?;
    }

    Ok(())
}

fn save_csv(passes: &[Vec<u32>]) -> anyhow::Result<()> {
    let mut output_file = std::fs::File::create("output.csv")?;
    for (i, pass) in passes.iter().enumerate() {
        write!(output_file, "{:04}", i)?;
        for &x in pass {
            write!(output_file, ", {x}")?;
        }
        writeln!(output_file)?
    }
    writeln!(output_file)?;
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
