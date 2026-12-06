use ssx_formats::ghost::{PoseBlock, pack_vector, unpack_vector};

use super::RewindBuffer;

impl RewindBuffer {
    pub fn set_rider_block(&mut self, slot: usize, block: Option<PoseBlock>) {
        if let Some(Some(x)) = self.snaps.get_mut(slot) {
            x.rider_block = block;
        }
    }

    pub fn played_slot(&self) -> Option<usize> {
        (self.active && self.snap(self.cur).is_some()).then_some(self.cur)
    }

    pub fn played_rider_block(&self, slot: usize, speed: f32) -> Option<PoseBlock> {
        let b = self.snap(slot)?.rider_block.as_ref()?;
        Some(if speed < 0.0 { reversed_velocity(b) } else { b.clone() })
    }
}

pub fn reversed_velocity(b: &PoseBlock) -> PoseBlock {
    let range = [b.speed(); 3];
    let v = unpack_vector(b.velocity, range).map(|x| -x);
    PoseBlock { velocity: pack_vector(v, range) | (b.velocity & 0xC000_0000), ..b.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx_formats::ghost::POSE_BLOCK_SIZE;

    fn block(velocity: u32, speed: u16) -> PoseBlock {
        let mut bytes: [u8; POSE_BLOCK_SIZE] = std::array::from_fn(|i| (i as u8).wrapping_mul(29).wrapping_add(3));
        bytes[0x1C..0x20].copy_from_slice(&velocity.to_be_bytes());
        bytes[0x22..0x24].copy_from_slice(&speed.to_be_bytes());
        PoseBlock::parse(&bytes).expect("a pose block")
    }

    #[test]
    fn the_velocity_is_reversed_over_its_stored_range() {
        let b = block((768 << 20) | (512 << 10) | 256 | 0x4000_0000, 0xC000);
        let r = reversed_velocity(&b);
        assert_eq!(r.velocity, (256 << 20) | (512 << 10) | 768 | 0x4000_0000);
        assert_eq!((r.velocity(), r.grinding(), r.boosting()), ([-1.0, 0.0, 1.0], true, false));
        assert_eq!(r.to_bytes()[..0x1C], b.to_bytes()[..0x1C]);
        assert_eq!(r.to_bytes()[0x20..], b.to_bytes()[0x20..]);
        let back = reversed_velocity(&r);
        assert_eq!(back, b, "reversed twice: the block it was");
    }

    #[test]
    fn the_packings_edges_are_the_games() {
        let b = block((1023 << 10) | 512 | 0x8000_0000, 0x4000);
        let r = reversed_velocity(&b);
        assert_eq!(r.velocity & 0x3FFF_FFFF, (1 << 10) | 512);
        assert!(r.boosting() && !r.grinding());
        let still = reversed_velocity(&block((600 << 20) | (300 << 10) | 512 | 0x8000_0000, 0x0000));
        assert_eq!(still.velocity, 0x8000_0000);
    }
}
