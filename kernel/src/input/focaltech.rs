//! FocalTech report decoding, independent from MMIO and architecture code.

pub const MAX_CONTACTS: usize = 10;
pub const FRAME_LEN: usize = 3 + 6 * MAX_CONTACTS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contact {
    /// FocalTech tracking ID, stable across slots and movement reports.
    pub id: u8,
    pub x: u16,
    pub y: u16,
}

/// Decode all active contacts after draining a complete ten-slot report.
/// Empty `TD_STATUS` values (zero or the FT5452's 0xff idle frame) release all
/// contacts. Otherwise inspect every slot: after one finger is lifted, another
/// active contact can remain beyond the reported touch count. Lift and unused
/// slots must not resurrect stale coordinates.
pub fn contacts(frame: &[u8; FRAME_LEN], output: &mut [Contact; MAX_CONTACTS]) -> usize {
    let reported = frame[2] & 0x0f;
    if reported == 0 || reported as usize > MAX_CONTACTS {
        return 0;
    }

    let mut count = 0;
    for slot in 0..MAX_CONTACTS {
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
        output[count] = Contact {
            id: point[2] >> 4,
            x: x.min(1079) as u16,
            y: y.min(2399) as u16,
        };
        count += 1;
    }
    count
}

/// Compatibility wrapper for the original single-contact driver interface.
pub fn first_contact(frame: &[u8; FRAME_LEN]) -> Option<Contact> {
    let mut decoded = [Contact { id: 0, x: 0, y: 0 }; MAX_CONTACTS];
    let count = contacts(frame, &mut decoded);
    (count != 0).then(|| decoded[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY: Contact = Contact { id: 0, x: 0, y: 0 };

    fn unused_frame() -> [u8; FRAME_LEN] {
        let mut frame = [0u8; FRAME_LEN];
        for slot in 0..MAX_CONTACTS {
            frame[3 + slot * 6] = 3 << 6;
        }
        frame
    }

    fn set_point(
        frame: &mut [u8; FRAME_LEN],
        slot: usize,
        event: u8,
        id: u8,
        x: u16,
        y: u16,
    ) {
        let point = &mut frame[3 + slot * 6..9 + slot * 6];
        point[0] = (event << 6) | ((x >> 8) as u8 & 0x0f);
        point[1] = x as u8;
        point[2] = (id << 4) | ((y >> 8) as u8 & 0x0f);
        point[3] = y as u8;
    }

    fn decode(frame: &[u8; FRAME_LEN]) -> ([Contact; MAX_CONTACTS], usize) {
        let mut output = [EMPTY; MAX_CONTACTS];
        let count = contacts(frame, &mut output);
        (output, count)
    }

    #[test]
    fn scales_and_clamps_maximum_coordinates() {
        let mut frame = unused_frame();
        frame[2] = 1;
        set_point(&mut frame, 0, 0, 3, 1349, 2999);
        frame[7] = 0xf0;
        assert_eq!(first_contact(&frame), Some(Contact { id: 3, x: 1079, y: 2399 }));
    }

    #[test]
    fn decodes_fractional_coordinate_bits() {
        let mut frame = unused_frame();
        frame[2] = 1;
        set_point(&mut frame, 0, 2, 0, 100, 200);
        frame[7] = 0xd0; // X fraction 3, Y fraction 1.
        assert_eq!(first_contact(&frame), Some(Contact { id: 0, x: 80, y: 160 }));
    }

    #[test]
    fn empty_and_idle_frames_release_contacts() {
        assert_eq!(first_contact(&[0u8; FRAME_LEN]), None);
        assert_eq!(first_contact(&[0xffu8; FRAME_LEN]), None);
    }

    #[test]
    fn ignores_lifted_and_unused_slots() {
        let mut frame = unused_frame();
        frame[2] = 2;
        set_point(&mut frame, 0, 1, 4, 500, 500);
        set_point(&mut frame, 1, 0, 7, 500, 1000);
        assert_eq!(first_contact(&frame), Some(Contact { id: 7, x: 400, y: 800 }));
        set_point(&mut frame, 1, 3, 7, 500, 1000);
        assert_eq!(first_contact(&frame), None);
    }

    #[test]
    fn accepts_a_real_contact_at_the_origin() {
        let mut frame = unused_frame();
        frame[2] = 1;
        set_point(&mut frame, 0, 0, 0, 0, 0);
        assert_eq!(first_contact(&frame), Some(Contact { id: 0, x: 0, y: 0 }));
    }

    #[test]
    fn rejects_out_of_range_coordinates() {
        let mut frame = unused_frame();
        frame[2] = 1;
        set_point(&mut frame, 0, 0, 0, 1350, 100);
        assert_eq!(first_contact(&frame), None);
    }

    #[test]
    fn decodes_simultaneous_contacts_with_tracking_ids() {
        let mut frame = unused_frame();
        frame[2] = 3;
        set_point(&mut frame, 0, 2, 9, 125, 250);
        set_point(&mut frame, 1, 0, 4, 500, 750);
        set_point(&mut frame, 2, 2, 12, 1000, 2000);
        let (decoded, count) = decode(&frame);
        assert_eq!(count, 3);
        assert_eq!(decoded[0], Contact { id: 9, x: 100, y: 200 });
        assert_eq!(decoded[1], Contact { id: 4, x: 400, y: 600 });
        assert_eq!(decoded[2], Contact { id: 12, x: 800, y: 1600 });
    }

    #[test]
    fn slot_reordering_does_not_change_contact_identity() {
        let mut frame = unused_frame();
        frame[2] = 2;
        set_point(&mut frame, 0, 2, 2, 600, 500);
        set_point(&mut frame, 1, 2, 1, 100, 100);
        let (decoded, count) = decode(&frame);
        assert_eq!(count, 2);
        assert_eq!(decoded[0], Contact { id: 2, x: 480, y: 400 });
        assert_eq!(decoded[1], Contact { id: 1, x: 80, y: 80 });
        assert_eq!(first_contact(&frame), Some(decoded[0]));
    }

    #[test]
    fn release_compacts_remaining_contacts() {
        let mut frame = unused_frame();
        frame[2] = 3;
        set_point(&mut frame, 0, 1, 1, 100, 100);
        set_point(&mut frame, 1, 2, 5, 500, 500);
        set_point(&mut frame, 2, 1, 8, 800, 800);
        let (decoded, count) = decode(&frame);
        assert_eq!(count, 1);
        assert_eq!(decoded[0], Contact { id: 5, x: 400, y: 400 });
    }

    #[test]
    fn finds_a_remaining_contact_beyond_the_reported_count() {
        let mut frame = unused_frame();
        // With two fingers down, lifting slot zero reduces TD_STATUS to one.
        // Slot one still describes the remaining finger and must not be lost.
        frame[2] = 1;
        set_point(&mut frame, 0, 1, 3, 100, 100);
        set_point(&mut frame, 1, 2, 7, 500, 1000);
        let (decoded, count) = decode(&frame);
        assert_eq!(count, 1);
        assert_eq!(decoded[0], Contact { id: 7, x: 400, y: 800 });
    }

    #[test]
    fn rejects_an_impossible_reported_contact_count() {
        let mut frame = unused_frame();
        frame[2] = 11;
        set_point(&mut frame, 0, 0, 1, 100, 100);
        assert_eq!(decode(&frame).1, 0);
    }
}
