//! Where the pictures of the strih wait for their turn.

use std::sync::Arc;

use grid_source::{Arrived, Decoded, Grid, Slot};
use st_card::card_compute::Card;
use st_card::{Held, Shelf};
use st_picture::{Picture, Size};
use tracing::warn;

use crate::marker::{Marker, Need, Twin};

/// Copies each picture to the card, and while TEST is needed a second time with the marker.
pub struct Keeper {
    card: Arc<Card>,
    grid: Grid,
    size: Size,
    rooms: usize,
    plain: Shelf,
    need: Need,
    marker: Marker,
    /// Only while TEST is needed.
    marked: Option<Shelf>,
    is_told: bool,
}

impl Keeper {
    /// For so many pictures of this size, which go out `latency_ms` after they were captured.
    pub fn new(
        card: &Arc<Card>,
        size: Size,
        rooms: usize,
        grid: Grid,
        latency_ms: u32,
        need: Need,
    ) -> Result<Self, st_card::card_compute::Error> {
        Ok(Self {
            card: Arc::clone(card),
            grid,
            size,
            rooms,
            plain: Shelf::new(card, size, rooms)?,
            need,
            marker: Marker::new(grid, latency_ms),
            marked: None,
            is_told: false,
        })
    }

    pub fn keep(&mut self, arrived: &Arrived) -> Result<Twin<Held>, String> {
        let Decoded::Whole(picture) = arrived.picture else {
            return Err("only half of it was decoded".into());
        };
        let size = Size::new(arrived.size.width as usize, arrived.size.height as usize);
        let picture = size.and_then(|size| Picture::new(size, picture.y, picture.u, picture.v));
        let picture = picture.map_err(|e| e.to_string())?;
        let plain = self.plain.keep(&picture).map_err(|e| e.to_string())?;
        let slot = self.grid.slot_of_stamp(arrived.stamp);
        if !self.need.is_there(slot) {
            self.marked = None;
            return Ok(Twin { plain, marked: None });
        }
        // PRO does not suffer from it.
        let marked = self.mark(&picture, slot);
        if let Err(e) = &marked
            && !self.is_told
        {
            warn!("TEST has no marker: {e:#}");
        }
        self.is_told = marked.is_err();
        Ok(Twin { plain, marked: marked.ok() })
    }

    fn mark(&mut self, picture: &Picture, slot: Slot) -> anyhow::Result<Held> {
        if self.marked.is_none() {
            self.marked = Some(Shelf::new(&self.card, self.size, self.rooms)?);
        }
        let marked = self.marker.draw(picture, slot)?;
        let shelf = self.marked.as_ref().unwrap_or(&self.plain);
        Ok(shelf.keep(&marked)?)
    }
}
