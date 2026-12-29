//! The small picture as another program takes it from the card. It needs a card that encodes H.264 and that can share its
//! memory: `scripts/card_validated.sh --test offer`.

mod common;

use std::time::Instant;

use card_compute::ash::vk;
use card_compute::{Choice, Job, Kit};
use card_share::vulkan::CardPictures;
use card_share::{ShareName, ShareReader};
use common::{Copies, LIMIT, Planes, first_wrong};
use st_card::{Both, Shelf, Shown, card_compute, card_share};
use st_picture::{Page, Plan, Share, Size};

#[test]
fn another_program_sees_what_the_processor_draws() {
    let folder = tempfile::tempdir().unwrap();
    let name = ShareName::under(folder.path(), "page").unwrap();
    let size = Size::new(1920, 1080).unwrap();
    let both = Both::open(&Choice::Best).expect("a card that computes and encodes H.264");
    let mut offer = both.offer(size, &name, None).unwrap();
    let shelf = Shelf::new(both.card(), size, 6).unwrap();
    assert!(!offer.is_seen());

    // As another program has it, on a device of its own.
    let other = Both::open(&Choice::Best).unwrap();
    let mut share = ShareReader::connect(&name).unwrap();
    let pictures = CardPictures::open(other.sharing(), &mut share).unwrap();
    assert!(offer.is_seen());
    let mut kit = Kit::new(other.card());
    let commands = kit.command_buffers(1).unwrap()[0];
    for n in 0..8 {
        let planes = [0, 1, 2].map(|m| Planes::new(size, (n + m) % 2 == 1, 3 * n + m));
        let [first, second, preview] = planes.each_ref().map(Planes::picture);
        let part = Share::of(n.into(), 7);
        let mut right = Page::of(size).unwrap();
        right.draw(&Plan { first, fade: Some((second, part)) }, &preview).unwrap();

        let [first, second, preview] = [first, second, preview].map(|picture| shelf.keep(&picture).unwrap());
        let shown = Shown { first, fade: Some((second, part)) };
        let began = Instant::now();
        while !offer.show(shown.clone(), preview.clone(), 1000 + i64::from(n)).unwrap() {
            assert!(began.elapsed() < LIMIT, "the card does not get done");
        }
        let after = u64::from(n);
        let picture = pictures.after_finished(&share, after, LIMIT).unwrap().expect("a picture in time");
        assert_eq!((picture.number, picture.grid_ns), (after + 1, 1000 + i64::from(n)));
        let seen: [_; 2] = pictures.planes(&picture).try_into().unwrap();
        let copies = Copies::of(other.card(), seen);
        // SAFETY: the images are of this card and stay until the wait is over: nothing is drawn meanwhile.
        let done = unsafe {
            let job = Job::begin(other.card(), commands, None).unwrap();
            let (stage, access) = (vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::TRANSFER_READ);
            pictures.record_acquire(job.commands(), &picture, other.card().family(), stage, access);
            copies.record(&job, seen);
            job.submit(0, &[], &[]).unwrap()
        };
        let [y, uv] = copies.read(other.card(), done);
        assert!(share.still_valid(&picture));
        assert_eq!((first_wrong(&y, right.y()), first_wrong(&uv, right.uv())), (None, None), "{n}");
    }
}
