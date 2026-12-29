// The small picture for the page of the operator: what goes out, and below it the preview, each two thirds as wide and
// as high as the sources. What is right is said by `page.rs` of st-picture: this gives the same, to the byte.

struct Settings {
    // The size of the sources.
    width: u32,
    height: u32,
    // How much of the second one is seen, out of WHOLE_SHARE.
    share: u32,
    // Which of them have only every second row of the colour (4:2:0): 1 the first, 2 the second, 4 the preview.
    halved: u32,
}

const WHOLE_SHARE = 65536u;
const PREVIEW = 2u;

var<immediate> settings: Settings;

// The first picture, the second one and the preview, each with room for 4:2:2. The planes of a picture lie one after the
// other: Y, U, V.
@group(0) @binding(0) var<storage, read> pictures: array<u32>;
@group(0) @binding(1) var brightness: texture_storage_2d<r8unorm, write>;
@group(0) @binding(2) var colour: texture_storage_2d<rg8unorm, write>;

fn byte(at: u32) -> u32 {
    return (pictures[at / 4u] >> (at % 4u * 8u)) & 255u;
}

// Where the plane of the brightness begins.
fn begin(picture: u32) -> u32 {
    return picture * 2u * settings.width * settings.height;
}

// The first of the two old samples in a row that a new one is made of. Its weight is 2 for every second one and 1 for
// the others; both are 3 together.
fn old(new_one: vec2<u32>) -> vec2<u32> {
    return new_one / 2u * 3u + new_one % 2u;
}

// Nine times the new sample of the brightness.
fn bright(picture: u32, at: vec2<u32>) -> u32 {
    let first = old(at);
    let weight = 2u - at % 2u;
    let place = begin(picture) + first.y * settings.width + first.x;
    let above = byte(place) * weight.x + byte(place + 1u) * (3u - weight.x);
    let below = byte(place + settings.width) * weight.x + byte(place + settings.width + 1u) * (3u - weight.x);
    return above * weight.y + below * (3u - weight.y);
}

// U and V together, in a row of the old colour.
fn pair(u: u32, plane: u32, row: u32, x: u32, weight: u32) -> vec2<u32> {
    let place = u + row * settings.width / 2u + x;
    let first = vec2(byte(place), byte(place + plane));
    let second = vec2(byte(place + 1u), byte(place + plane + 1u));
    return first * weight + second * (3u - weight);
}

// Nine times the new samples of the colour.
fn coloured(picture: u32, at: vec2<u32>) -> vec2<u32> {
    let first = old(at);
    let weight = 2u - at % 2u;
    let u = begin(picture) + settings.width * settings.height;
    if ((settings.halved >> picture) & 1u) == 1u {
        let plane = settings.width / 2u * (settings.height / 2u);
        return pair(u, plane, first.y, first.x, weight.x) * weight.y
            + pair(u, plane, first.y + 1u, first.x, weight.x) * (3u - weight.y);
    }
    let plane = settings.width / 2u * settings.height;
    let row = 3u * at.y;
    return pair(u, plane, row, first.x, weight.x)
        + pair(u, plane, row + 1u, first.x, weight.x)
        + pair(u, plane, row + 2u, first.x, weight.x);
}

fn mix(first: u32, second: u32) -> f32 {
    let sum = first * (WHOLE_SHARE - settings.share) + second * settings.share;
    return f32((sum + 9u * WHOLE_SHARE / 2u) / (9u * WHOLE_SHARE)) / 255.0;
}

fn rounded(sum: u32) -> f32 {
    return f32((sum + 4u) / 9u) / 255.0;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) here: vec3<u32>) {
    // Of each of the two.
    let size = vec2(settings.width, settings.height) / 3u * 2u;
    if here.x < size.x && here.y < 2u * size.y {
        let at = vec2(here.x, here.y % size.y);
        var sample = 0.0;
        if here.y >= size.y {
            sample = rounded(bright(PREVIEW, at));
        } else if settings.share == 0u {
            sample = rounded(bright(0u, at));
        } else {
            sample = mix(bright(0u, at), bright(1u, at));
        }
        textureStore(brightness, here.xy, vec4(sample));
    }
    let pairs = size / 2u;
    if here.x < pairs.x && here.y < 2u * pairs.y {
        let at = vec2(here.x, here.y % pairs.y);
        var both = vec2(0.0);
        if here.y >= pairs.y {
            let sum = coloured(PREVIEW, at);
            both = vec2(rounded(sum.x), rounded(sum.y));
        } else if settings.share == 0u {
            let sum = coloured(0u, at);
            both = vec2(rounded(sum.x), rounded(sum.y));
        } else {
            let first = coloured(0u, at);
            let second = coloured(1u, at);
            both = vec2(mix(first.x, second.x), mix(first.y, second.y));
        }
        textureStore(colour, here.xy, vec4(both, 0.0, 0.0));
    }
}
