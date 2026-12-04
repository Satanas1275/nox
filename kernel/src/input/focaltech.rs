//! FocalTech report decoding, independent from MMIO and architecture code.

pub const MAX_CONTACTS: usize = 10;
pub const FRAME_LEN: usize = 3 + 6 * MAX_CONTACTS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contact {
    pub x: u16,
    pub y: u16,
}

/// Decode the first active contact after draining a complete ten-slot report.
/// Empty `TD_STATUS` values (zero or the FT5452's 0xff idle frame) release all
/// contacts. Lift and unused slots must not resurrect stale coordinates.
pub fn first_contact(frame: &[u8; FRAME_LEN]) -> Option<Contact> {
    let contacts = frame[2] & 0x0f;
    if contacts == 0 || contacts as usize > MAX_CONTACTS {
        return None;
    }
    for slot in 0..contacts as usize {
        let point = &frame[3 + slot * 6..9 + slot * 6];
        let event = point[0] >> 6;
        if event == 1 || event == 3 {
            continue;
        }
        let raw_x = (((point[0] & 0x0f) as u32) << 8) | point[1] as u32;
        let raw_y = (((point[2] & 0x0f) as u32) << 8) | point[3] as u32;
        if raw_x > 1349 || raw_y > 2999 {
            continue;
        }
        // Raw panel units are 1.25 times the 1080x2400 output. Two fractional
        // bits for each axis are packed into the fifth byte of the slot.
        let x = (raw_x * 4 + (point[4] >> 6) as u32) / 5;
        let y = (raw_y * 4 + ((point[4] >> 4) as u32 & 3)) / 5;
        return Some(Contact {
            x: x.min(1079) as u16,
            y: y.min(2399) as u16,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_point(frame: &mut [u8; FRAME_LEN], slot: usize, event: u8, x: u16, y: u16) {
        let point = &mut frame[3 + slot * 6..9 + slot * 6];
        point[0] = (event << 6) | ((x >> 8) as u8 & 0x0f);
        point[1] = x as u8;
        point[2] = (y >> 8) as u8;
        point[3] = y as u8;
    }

    #[test]
    fn scales_and_clamps_maximum_coordinates() {
        let mut frame = [0u8; FRAME_LEN];
        frame[2] = 1;
        set_point(&mut frame, 0, 0, 1349, 2999);
        frame[7] = 0xf0;
        assert_eq!(first_contact(&frame), Some(Contact { x: 1079, y: 2399 }));
    }

    #[test]
    fn decodes_fractional_coordinate_bits() {
        let mut frame = [0u8; FRAME_LEN];
        frame[2] = 1;
        set_point(&mut frame, 0, 2, 100, 200);
        frame[7] = 0xd0; // X fraction 3, Y fraction 1.
        assert_eq!(first_contact(&frame), Some(Contact { x: 80, y: 160 }));
    }

    #[test]
    fn empty_and_idle_frames_release_contacts() {
        assert_eq!(first_contact(&[0u8; FRAME_LEN]), None);
        assert_eq!(first_contact(&[0xffu8; FRAME_LEN]), None);
    }

    #[test]
    fn ignores_lifted_and_unused_slots() {
        let mut frame = [0u8; FRAME_LEN];
        frame[2] = 2;
        set_point(&mut frame, 0, 1, 500, 500);
        set_point(&mut frame, 1, 0, 500, 1000);
        assert_eq!(first_contact(&frame), Some(Contact { x: 400, y: 800 }));
        set_point(&mut frame, 1, 3, 500, 1000);
        assert_eq!(first_contact(&frame), None);
    }

    #[test]
    fn accepts_a_real_contact_at_the_origin() {
        let mut frame = [0u8; FRAME_LEN];
        frame[2] = 1;
        assert_eq!(first_contact(&frame), Some(Contact { x: 0, y: 0 }));
    }

    #[test]
    fn rejects_out_of_range_coordinates() {
        let mut frame = [0u8; FRAME_LEN];
        frame[2] = 1;
        set_point(&mut frame, 0, 0, 1350, 100);
        assert_eq!(first_contact(&frame), None);
    }
}
