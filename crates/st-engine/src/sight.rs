//! What goes out in the size of the sources, for `streamer-ndi`.

use std::sync::Arc;

use grid_source::Slot;
use st_beside::sight::{Seen, Sights};
use st_picture::{Error, Plain, Plan};

/// Draws the picture of a slot, while somebody takes it.
pub fn show(sights: &Sights, slot: Slot, plan: &Plan) -> Result<(), Error> {
    if sights.receiver_count() == 0 {
        return Ok(());
    }
    let mut plain = Plain::of(plan.first.size())?;
    plain.draw(plan)?;
    let [width, height] = [plain.size().width(), plain.size().height()].map(|side| side as u32);
    let seen = Seen { slot: slot.0 as i64, width, height, pixels: plain.into_bytes() };
    // The last one may have left just now.
    let _ = sights.send(Arc::new(seen));
    Ok(())
}

#[cfg(test)]
mod tests {
    use st_beside::sight::sights;
    use st_picture::{Picture, Share, Size};
    use tokio::sync::broadcast::error::TryRecvError;

    use super::*;

    #[test]
    fn whoever_takes_it_sees_what_goes_out() {
        let sights = sights();
        let size = Size::new(4, 2).unwrap();
        let [first, second] = [[100; 16], [200; 16]];
        let of = |bytes| Picture::in_one(size, bytes).unwrap();
        let plan = Plan { first: of(&first), fade: Some((of(&second), Share::of(1, 4))) };
        show(&sights, Slot(6), &plan).unwrap();
        let mut takes = sights.subscribe();
        show(&sights, Slot(7), &plan).unwrap();
        let seen = Seen { slot: 7, width: 4, height: 2, pixels: vec![125; 12] };
        assert_eq!(takes.try_recv().as_deref(), Ok(&seen));
        assert_eq!(takes.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn a_picture_that_cannot_be_drawn_is_told() {
        let sights = sights();
        let odd = Size::new(4, 3).unwrap();
        let plan = Plan { first: Picture::in_one(odd, &[0; 24]).unwrap(), fade: None };
        assert_eq!(show(&sights, Slot(1), &plan), Ok(()), "nobody wants it");
        let _takes = sights.subscribe();
        assert_eq!(show(&sights, Slot(1), &plan), Err(Error::UnusableSize(4, 3)));
    }
}
