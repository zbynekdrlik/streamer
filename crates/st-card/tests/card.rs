//! The picture of the card against that of the processor, on the Vulkan that computes on the processor
//! (`mesa-vulkan-drivers`). Without it these tests fail.

use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use card_compute::ash::vk;
use card_compute::{
    Card, Choice, DOWNLOADING, DRAWN, Found, Image, Job, Kit, Mapped, READING, UPLOADED, Wants, point,
};
use st_card::{Both, Broken, Drawer, Full, Held, Pager, Shelf, Shown, card_compute};
use st_picture::{Page, Picture, Plan, Program, Share, Size, cpu};

/// More than any work here takes on a busy machine.
const LIMIT: Duration = Duration::from_secs(20);

fn card() -> Arc<Card> {
    let wants = |found: &Found| {
        let family = found.family(vk::QueueFlags::COMPUTE, vk::QueueFlags::empty())?;
        Some(Wants::lanes(family, [1.0]))
    };
    // SAFETY: nothing but a lane is wanted.
    let card = unsafe { Card::open(c"streamer's tests", &Choice::Software, wants) };
    Arc::new(card.expect("Vulkan on the processor (mesa-vulkan-drivers)"))
}

/// Planes of a picture with everything in them: noise, steps from black to white, and flat parts.
struct Planes(Size, [Vec<u8>; 3]);

impl Planes {
    fn new(size: Size, is_halved: bool, seed: u32) -> Self {
        let mut noise = seed;
        let mut plane = |width: usize, height: usize| -> Vec<u8> {
            let mut sample = |x: usize, y: usize| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                match (x / 9 + y / 7 + seed as usize) % 3 {
                    0 => (noise >> 24) as u8,
                    1 => 255 * ((x + y) % 2) as u8,
                    _ => 90,
                }
            };
            (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| sample(x, y)).collect()
        };
        let (width, height) = (size.width(), size.height());
        let rows = if is_halved { height / 2 } else { height };
        Self(size, [plane(width, height), plane(width / 2, rows), plane(width / 2, rows)])
    }

    fn picture(&self) -> Picture<'_> {
        let Self(size, [y, u, v]) = self;
        Picture::new(*size, y, u, v).unwrap()
    }
}

/// Copies images back.
struct Copies {
    buffers: [(vk::Buffer, Mapped); 2],
    /// All of their memory is its.
    _kit: Kit,
}

impl Copies {
    fn of(card: &Arc<Card>, images: &[Image; 2]) -> Self {
        let mut kit = Kit::new(card);
        let buffers = images.map(|image| {
            let bytes = image.extent.width * image.extent.height;
            let bytes = if image.format == vk::Format::R8_UNORM { bytes } else { 2 * bytes };
            kit.system_buffer(bytes as usize, vk::BufferUsageFlags::TRANSFER_DST).unwrap()
        });
        Self { buffers, _kit: kit }
    }

    /// The images were drawn, and stay as they are until the job is done.
    fn record(&self, job: &Job, images: &[Image; 2]) {
        let whole =
            vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1);
        // SAFETY: everything is of this card and lives until the wait is over.
        unsafe {
            for (image, (buffer, _)) in images.iter().zip(&self.buffers) {
                let region = [vk::BufferImageCopy::default()
                    .image_subresource(whole)
                    .image_extent(image.extent.into())];
                let (from, layout) = (image.image, vk::ImageLayout::GENERAL);
                job.card().device().cmd_copy_image_to_buffer(job.commands(), from, layout, *buffer, &region);
            }
            job.barrier(UPLOADED, READING);
        }
    }

    fn read(&self, card: &Card, number: u64) -> [Vec<u8>; 2] {
        card.wait_for(0, number, LIMIT).unwrap();
        // SAFETY: the card is done with them.
        [0, 1].map(|n| unsafe { self.buffers[n].1.bytes() }.to_vec())
    }
}

/// What was drawn in a place.
fn read(card: &Arc<Card>, drawer: &Drawer, place: usize) -> [Vec<u8>; 2] {
    let copies = Copies::of(card, drawer.program(place));
    let mut kit = Kit::new(card);
    let commands = kit.command_buffers(1).unwrap()[0];
    // SAFETY: the images were drawn, everything is of this card and lives until the wait is over.
    let number = unsafe {
        let job = Job::begin(card, commands, None).unwrap();
        job.barrier(DRAWN, DOWNLOADING);
        copies.record(&job, drawer.program(place));
        job.submit(0, &[], &[]).unwrap()
    };
    copies.read(card, number)
}

fn first_wrong(drawn: &[u8], right: &[u8]) -> Option<usize> {
    assert_eq!(drawn.len(), right.len());
    drawn.iter().zip(right).position(|(drawn, right)| drawn != right)
}

/// Draws the same with both and compares every sample.
fn compare(size: Size, first: (bool, u32), fade: Option<((bool, u32), Share)>) {
    let card = card();
    let planes = |(is_halved, seed)| Planes::new(size, is_halved, seed);
    let (one, other) = (planes(first), fade.map(|(second, share)| (planes(second), share)));
    let plan =
        Plan { first: one.picture(), fade: other.as_ref().map(|(planes, share)| (planes.picture(), *share)) };
    let mut right = Program::of(size);
    cpu::draw(&plan, &mut right).unwrap();

    let shelf = Shelf::new(&card, size, 2).unwrap();
    let keep = |picture: &Picture| shelf.keep(picture).unwrap();
    let shown = Shown {
        first: keep(&plan.first),
        fade: plan.fade.as_ref().map(|(second, share)| (keep(second), *share)),
    };
    let mut drawer = Drawer::new(&card, 0, size, 1, &[]).unwrap();
    // SAFETY: nobody else reads the images.
    let drawn = unsafe { drawer.draw(0, shown, &[], LIMIT) }.unwrap();
    let (semaphores, values) = ([drawer.timeline()], [drawn]);
    let info = vk::SemaphoreWaitInfo::default().semaphores(&semaphores).values(&values);
    // SAFETY: the semaphore lives as long as the card.
    unsafe { card.device().wait_semaphores(&info, LIMIT.as_nanos() as u64) }
        .expect("it says when it is drawn");
    let [y, uv] = read(&card, &drawer, 0);
    let name = format!("{} x {}, {first:?}, {fade:?}", size.width(), size.height());
    assert_eq!((first_wrong(&y, right.y()), first_wrong(&uv, right.uv())), (None, None), "{name}");
}

#[test]
fn a_picture_is_the_one_of_the_processor() {
    for (width, height) in [(64, 32), (2, 2), (6, 10), (50, 34), (240, 136)] {
        let size = Size::new(width, height).unwrap();
        for first in [(false, 1), (true, 2)] {
            compare(size, first, None);
        }
    }
    compare(Size::new(10, 7).unwrap(), (false, 3), None);
}

#[test]
fn a_fade_is_the_one_of_the_processor() {
    let size = Size::new(62, 38).unwrap();
    for (first, second) in [(false, false), (true, false), (false, true), (true, true)] {
        for part in [0, 1, 13, 59, 60] {
            compare(size, (first, 4), Some(((second, 5), Share::of(part, 60))));
        }
    }
}

/// The small picture for the page, with every mix of 4:2:2 and 4:2:0.
#[test]
fn the_page_is_the_one_of_the_processor() {
    let card = card();
    for (size, part) in [((12, 6), None), ((60, 42), Some(0)), ((60, 42), Some(13)), ((252, 138), Some(60))] {
        let size = Size::new(size.0, size.1).unwrap();
        // The pager holds the last three until it draws again.
        let shelf = Shelf::new(&card, size, 6).unwrap();
        let mut pager = Pager::new(&card, 0, size).unwrap();
        for halved in 0..8 {
            let planes = [0, 1, 2].map(|n| Planes::new(size, halved >> n & 1 == 1, 7 * halved + n));
            let [first, second, preview] = planes.each_ref().map(Planes::picture);
            let share = part.map(|part| Share::of(part, 60));
            let mut right = Page::of(size).unwrap();
            right.draw(&Plan { first, fade: share.map(|share| (second, share)) }, &preview).unwrap();

            let [first, second, preview] =
                [first, second, preview].map(|picture| shelf.keep(&picture).unwrap());
            let shown = Shown { first, fade: share.map(|share| (second, share)) };
            let mut copies = None;
            let then = |job: &Job, images: &[Image; 2]| {
                copies.insert(Copies::of(&card, images)).record(job, images);
            };
            // SAFETY: the images are only read, and the buffers live until the wait is over.
            let drawn =
                unsafe { pager.draw(shown, preview, then, &[]) }.unwrap().expect("nothing was before it");
            let [y, uv] = copies.unwrap().read(&card, drawn);
            let name = format!("{} x {}, {part:?}, {halved}", size.width(), size.height());
            assert_eq!((first_wrong(&y, right.y()), first_wrong(&uv, right.uv())), (None, None), "{name}");
        }
    }
    let crooked = Size::new(16, 6).unwrap();
    assert!(Pager::new(&card, 0, crooked).is_err(), "no size for a page");
}

#[test]
fn a_shelf_gives_a_room_again_when_nobody_needs_it() {
    let card = card();
    let size = Size::new(16, 8).unwrap();
    let shelf = Shelf::new(&card, size, 2).unwrap();
    let planes = Planes::new(size, false, 1);
    let keep = || shelf.keep(&planes.picture()).map(|_: Held| ());
    let first = shelf.keep(&planes.picture()).unwrap();
    let second = shelf.keep(&planes.picture()).unwrap();
    assert_eq!(keep(), Err(Full::NoRoom));
    let again = second.clone();
    drop(second);
    assert_eq!(keep(), Err(Full::NoRoom), "somebody still has it");
    // The drawer holds what the card reads until something else is drawn in the same place.
    let mut drawer = Drawer::new(&card, 0, size, 2, &[]).unwrap();
    // SAFETY: nobody else reads the images.
    let mut draw = |place, first| unsafe { drawer.draw(place, Shown { first, fade: None }, &[], LIMIT) };
    draw(0, again.clone()).unwrap();
    drop(again);
    assert_eq!(keep(), Err(Full::NoRoom));
    draw(1, first.clone()).unwrap();
    assert_eq!(keep(), Err(Full::NoRoom));
    draw(0, first).unwrap();
    assert_eq!(keep(), Ok(()));
    let small = Size::new(8, 8).unwrap();
    assert_eq!(shelf.keep(&Planes::new(small, false, 1).picture()).err(), Some(Full::OtherSize(small, size)));
    drop(drawer);
    assert_eq!((keep(), shelf.keep(&planes.picture()).is_ok()), (Ok(()), true));
}

/// Two places are drawn one after the other, and each has its own picture.
#[test]
fn each_place_has_its_own_picture() {
    let card = card();
    let size = Size::new(32, 16).unwrap();
    let shelf = Shelf::new(&card, size, 2).unwrap();
    let mut drawer = Drawer::new(&card, 0, size, 2, &[]).unwrap();
    let pictures = [Planes::new(size, false, 6), Planes::new(size, true, 7)];
    for (place, planes) in pictures.iter().enumerate() {
        let first = shelf.keep(&planes.picture()).unwrap();
        // SAFETY: nobody else reads the images.
        unsafe { drawer.draw(place, Shown { first, fade: None }, &[], LIMIT) }.unwrap();
    }
    for (place, planes) in pictures.iter().enumerate() {
        let mut right = Program::of(size);
        cpu::draw(&Plan { first: planes.picture(), fade: None }, &mut right).unwrap();
        let [y, uv] = read(&card, &drawer, place);
        assert!(y == right.y() && uv == right.uv(), "{place}");
    }
}

/// Work that waits for it hangs until it is opened.
struct Gate(Arc<Card>, vk::Semaphore);

impl Gate {
    fn new(card: &Arc<Card>) -> Self {
        let mut kind = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
        // SAFETY: `info` lives through the call.
        let gate = unsafe { card.device().create_semaphore(&info, None) }.unwrap();
        Self(Arc::clone(card), gate)
    }

    fn opened(&self) -> vk::SemaphoreSubmitInfo<'static> {
        point(self.1, 1)
    }

    fn open(&self) {
        let info = vk::SemaphoreSignalInfo::default().semaphore(self.1).value(1);
        // SAFETY: nobody else signals it.
        unsafe { self.0.device().signal_semaphore(&info) }.unwrap();
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        // Work that still waits for it would hang for ever.
        assert!(self.0.finished(0, LIMIT) || std::thread::panicking(), "the card still needs it");
        // SAFETY: the card is done with it.
        unsafe { self.0.device().destroy_semaphore(self.1, None) };
    }
}

/// The card may hang when a broadcast ends, and it must not lose what it still reads.
#[test]
fn what_the_card_still_needs_outlives_the_drawer() {
    let card = card();
    let size = Size::new(16, 8).unwrap();
    let shelf = Shelf::new(&card, size, 1).unwrap();
    let planes = Planes::new(size, false, 1);
    let mut drawer = Drawer::new(&card, 0, size, 1, &[]).unwrap();
    let first = shelf.keep(&planes.picture()).unwrap();

    let gate = Gate::new(&card);
    // SAFETY: nobody else reads the images, and the semaphore is of this card.
    unsafe { drawer.draw(0, Shown { first, fade: None }, &[gate.opened()], LIMIT) }.unwrap();
    drop(drawer);
    assert_eq!(shelf.keep(&planes.picture()).err(), Some(Full::NoRoom));

    gate.open();
    let end = Instant::now() + LIMIT;
    while shelf.keep(&planes.picture()).is_err() {
        assert!(Instant::now() < end, "it is never given back");
        sleep(Duration::from_millis(5));
    }
    // The thread that waited has the card until its end, and a test must not end before it.
    drop((shelf, gate));
    while Arc::strong_count(&card) > 1 {
        assert!(Instant::now() < end, "somebody still has the card");
        sleep(Duration::from_millis(5));
    }
}

/// The broadcast comes first: while the card is busy the page keeps the picture that it has.
#[test]
fn a_page_is_left_out_while_the_card_is_busy() {
    let card = card();
    let size = Size::new(12, 6).unwrap();
    let shelf = Shelf::new(&card, size, 2).unwrap();
    let planes = Planes::new(size, false, 1);
    let first = shelf.keep(&planes.picture()).unwrap();
    let mut drawer = Drawer::new(&card, 0, size, 1, &[]).unwrap();
    let mut pager = Pager::new(&card, 0, size).unwrap();
    let mut page = |preview| {
        let shown = Shown { first: first.clone(), fade: None };
        // SAFETY: nobody uses the images.
        unsafe { pager.draw(shown, preview, |_, _| (), &[]) }.unwrap()
    };
    let gate = Gate::new(&card);
    // SAFETY: nobody else reads the images, and the semaphore is of this card.
    unsafe { drawer.draw(0, Shown { first: first.clone(), fade: None }, &[gate.opened()], LIMIT) }.unwrap();
    let waits = page(first.clone()).expect("the first one");
    assert_eq!(page(shelf.keep(&planes.picture()).unwrap()), None);
    assert!(shelf.keep(&planes.picture()).is_ok(), "what was left out is not held");
    gate.open();
    card.wait_for(0, waits, LIMIT).unwrap();
    assert!(page(first.clone()) > Some(waits));
}

/// No Vulkan on the processor encodes H.264.
#[test]
fn a_card_that_does_not_encode_is_refused_with_the_reason() {
    let refused = Both::open(&Choice::Software).err().expect("a refusal");
    assert!(matches!(refused, Broken::Encoding(_)), "{refused}");
}
