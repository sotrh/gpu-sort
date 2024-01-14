@group(0)
@binding(0)
var<storage, read_write> data: array<u32>;

struct Settings {
    num_pairs: u32,
    offset: u32,
}

@group(0)
@binding(1)
var<uniform> settings: Settings;

@compute
@workgroup_size(64, 1, 1)
fn even_odd_sort(
    @builtin(global_invocation_id)
    gid: vec3<u32>,
) {
    if gid.x >= settings.num_pairs {
        return;
    }

    let num_items = settings.num_pairs * 2u;
    let a = gid.x * 2u + settings.offset;
    // let b = a + 1u;
    let b = (a + 1u) % num_items; // Should wrap around to the first

    if a < b && data[a] > data[b] {
        let temp = data[a];
        data[a] = data[b];
        data[b] = temp;
    }

    // data[a] = settings.offset;
    // data[b] = settings.offset;
}