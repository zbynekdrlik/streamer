// The small picture for the page of the operator: the preview, two thirds as wide and as high as the sources, and below it
// all four sources side by side, each a sixth as wide and as high. What is right is said by `page.rs` of st-picture: this
// gives the same, to the byte.

struct Settings {
    // The size of the sources.
    width: u32,
    height: u32,
    // Which of the sources is in the preview.
    preview: u32,
    // Which of them have only every second row of the colour (4:2:0): 1 the first source, 2 the next, 4 and 8.
    halved: u32,
}

var<immediate> settings: Settings;

// The four sources, each with room for 4:2:2. The planes of a picture lie one after the other: Y, U, V.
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

fn is_halved(picture: u32) -> bool {
    return ((settings.halved >> picture) & 1u) == 1u;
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
    if is_halved(picture) {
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

// Six samples in a row, together.
fn six(place: u32) -> u32 {
    var sum = 0u;
    for (var n = 0u; n < 6u; n++) {
        sum += byte(place + n);
    }
    return sum;
}

// The mean of six by six.
fn small_bright(picture: u32, at: vec2<u32>) -> f32 {
    let place = begin(picture) + 6u * at.y * settings.width + 6u * at.x;
    var sum = 0u;
    for (var row = 0u; row < 6u; row++) {
        sum += six(place + row * settings.width);
    }
    return f32((sum + 18u) / 36u) / 255.0;
}

fn small_coloured(picture: u32, at: vec2<u32>) -> vec2<f32> {
    let width = settings.width / 2u;
    let rows = select(12u, 6u, is_halved(picture));
    let plane = width * settings.height / 12u * rows;
    let u = begin(picture) + settings.width * settings.height + rows * at.y * width + 6u * at.x;
    var sum = vec2(0u);
    for (var row = 0u; row < rows; row++) {
        sum += vec2(six(u + row * width), six(u + plane + row * width));
    }
    return vec2<f32>((sum + 3u * rows) / (6u * rows)) / 255.0;
}

fn rounded(sum: u32) -> f32 {
    return f32((sum + 4u) / 9u) / 255.0;
}

fn bright_at(at: vec2<u32>, large: vec2<u32>) -> f32 {
    if at.y < large.y {
        return rounded(bright(settings.preview, at));
    }
    let width = large.x / 4u;
    return small_bright(at.x / width, vec2(at.x % width, at.y - large.y));
}

fn colour_at(at: vec2<u32>, large: vec2<u32>) -> vec2<f32> {
    if at.y < large.y {
        let sum = coloured(settings.preview, at);
        return vec2(rounded(sum.x), rounded(sum.y));
    }
    let width = large.x / 4u;
    return small_coloured(at.x / width, vec2(at.x % width, at.y - large.y));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) here: vec3<u32>) {
    // Of the preview.
    let large = vec2(settings.width, settings.height) / 3u * 2u;
    let height = settings.height / 6u * 5u;
    if here.x < large.x && here.y < height {
        textureStore(brightness, here.xy, vec4(bright_at(here.xy, large)));
    }
    if here.x < large.x / 2u && here.y < height / 2u {
        textureStore(colour, here.xy, vec4(colour_at(here.xy, large / 2u), 0.0, 0.0));
    }
}
