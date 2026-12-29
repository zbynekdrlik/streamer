// The picture that is broadcast, twice as wide and twice as high as the sources. What is right is said by `cpu.rs` of
// st-picture: this gives the same, to the byte, and why it is counted this way is written there.
//
// A group makes 16 x 16 samples of the brightness and the 8 x 8 pairs of the colour that belong to them. What more than
// one sample needs is made once for all of the group: first the old samples as they are seen in the fade, then the rows
// of the brightness in their new width.

struct Settings {
    // The size of the sources.
    width: u32,
    height: u32,
    // How much of the second one is seen, out of WHOLE_SHARE.
    share: u32,
    // Which of them have only every second row of the colour (4:2:0): 1 the first, 2 the second.
    halved: u32,
}

const WHOLE_SHARE = 65536u;

var<immediate> settings: Settings;

// The planes of a picture one after the other: Y, U, V.
@group(0) @binding(0) var<storage, read> first: array<u32>;
@group(0) @binding(1) var<storage, read> second: array<u32>;
@group(0) @binding(2) var brightness: texture_storage_2d<r8unorm, write>;
@group(0) @binding(3) var colour: texture_storage_2d<rg8unorm, write>;

// The weights are 2048 together, in one direction.
const BITS = 11u;

var<private> bright: array<array<i32, 6>, 2> =
    array(array(15, -139, 555, 1828, -273, 62), array(62, -273, 1828, 555, -139, 15));
var<private> coloured: array<array<i32, 6>, 2> =
    array(array(4, -63, 247, 1992, -174, 42), array(62, -303, 1573, 901, -217, 32));

// The old samples that the group needs. New ones with the numbers 2n and 2n + 1 are made of the old ones from n - 3 to
// n + 3, so there are three more at each side.
const COLUMNS = 14u;
const ROWS = 14u;
const PAIRS = 10u;
var<workgroup> seen: array<i32, 196>;
var<workgroup> seen_colour: array<vec2<i32>, 80>;
// The rows of the brightness, already as wide as the new picture.
var<workgroup> wide: array<i32, 224>;

fn first_byte(at: u32) -> i32 {
    return i32((first[at / 4u] >> (at % 4u * 8u)) & 255u);
}

fn second_byte(at: u32) -> i32 {
    return i32((second[at / 4u] >> (at % 4u * 8u)) & 255u);
}

fn mix(one: i32, other: i32) -> i32 {
    let sum = u32(one) * (WHOLE_SHARE - settings.share) + u32(other) * settings.share;
    return i32((sum + WHOLE_SHARE / 2u) / WHOLE_SHARE);
}

// The nearest sample to a sum. The filter can go beyond black and white.
fn rounded(sum: i32, bits: u32) -> i32 {
    return clamp((sum + (1i << (bits - 1u))) >> bits, 0, 255);
}

// Beyond the ends of a line its first and its last sample go on.
fn within(at: i32, length: u32) -> u32 {
    return u32(clamp(at, 0, i32(length) - 1));
}

// U and V of the first picture as if it had all of its rows.
fn first_pair(at: vec2<u32>) -> vec2<i32> {
    let width = settings.width / 2u;
    let u = settings.width * settings.height;
    if (settings.halved & 1u) == 0u {
        let place = u + at.y * width + at.x;
        return vec2(first_byte(place), first_byte(place + width * settings.height));
    }
    let height = settings.height / 2u;
    let odd = at.y % 2u;
    var sum = vec2(0i);
    for (var n = 0u; n < 6u; n++) {
        let row = within(i32(at.y / 2u + odd + n) - 3, height);
        let place = u + row * width + at.x;
        sum += vec2(first_byte(place), first_byte(place + width * height)) * bright[odd][n];
    }
    return vec2(rounded(sum.x, BITS), rounded(sum.y, BITS));
}

// The same of the second one. WGSL has no way to hand over a buffer.
fn second_pair(at: vec2<u32>) -> vec2<i32> {
    let width = settings.width / 2u;
    let u = settings.width * settings.height;
    if (settings.halved & 2u) == 0u {
        let place = u + at.y * width + at.x;
        return vec2(second_byte(place), second_byte(place + width * settings.height));
    }
    let height = settings.height / 2u;
    let odd = at.y % 2u;
    var sum = vec2(0i);
    for (var n = 0u; n < 6u; n++) {
        let row = within(i32(at.y / 2u + odd + n) - 3, height);
        let place = u + row * width + at.x;
        sum += vec2(second_byte(place), second_byte(place + width * height)) * bright[odd][n];
    }
    return vec2(rounded(sum.x, BITS), rounded(sum.y, BITS));
}

@compute @workgroup_size(16, 16)
fn main(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_id) here: vec3<u32>,
    @builtin(local_invocation_index) index: u32,
) {
    if index < COLUMNS * ROWS {
        let x = within(i32(group.x * 8u + index % COLUMNS) - 3, settings.width);
        let y = within(i32(group.y * 8u + index / COLUMNS) - 3, settings.height);
        let place = y * settings.width + x;
        var sample = first_byte(place);
        if settings.share > 0u {
            sample = mix(sample, second_byte(place));
        }
        seen[index] = sample;
    }
    if index < PAIRS * 8u {
        let x = within(i32(group.x * 4u + index % PAIRS) - 3, settings.width / 2u);
        let at = vec2(x, min(group.y * 8u + index / PAIRS, settings.height - 1u));
        var pair = first_pair(at);
        if settings.share > 0u {
            let other = second_pair(at);
            pair = vec2(mix(pair.x, other.x), mix(pair.y, other.y));
        }
        seen_colour[index] = pair;
    }
    workgroupBarrier();

    if index < ROWS * 16u {
        let odd = here.x % 2u;
        let start = index / 16u * COLUMNS + here.x / 2u + odd;
        var sum = 0i;
        for (var n = 0u; n < 6u; n++) {
            sum += seen[start + n] * bright[odd][n];
        }
        wide[index] = sum;
    }
    workgroupBarrier();

    let at = group.xy * 16u + here.xy;
    if all(at < vec2(settings.width, settings.height) * 2u) {
        let odd = here.y % 2u;
        var sum = 0i;
        for (var n = 0u; n < 6u; n++) {
            sum += wide[(here.y / 2u + odd + n) * 16u + here.x] * bright[odd][n];
        }
        // Both directions are rounded together.
        textureStore(brightness, at, vec4(f32(rounded(sum, 2u * BITS)) / 255.0));
    }
    let pair = group.xy * 8u + here.xy;
    if all(here.xy < vec2(8u)) && all(pair < vec2(settings.width, settings.height)) {
        let odd = here.x % 2u;
        let start = here.y * PAIRS + here.x / 2u + odd;
        var sum = vec2(0i);
        for (var n = 0u; n < 6u; n++) {
            sum += seen_colour[start + n] * coloured[odd][n];
        }
        let pair_here = vec2(rounded(sum.x, BITS), rounded(sum.y, BITS));
        textureStore(colour, pair, vec4(vec2<f32>(pair_here) / 255.0, 0.0, 0.0));
    }
}
