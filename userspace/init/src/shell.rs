//! Allocation-free shell state and gesture recognition, independent of MMIO.

pub const MAX_CONTACTS: usize = 10;
pub const TRAIL_CAPACITY: usize = 64;
pub const HOME_CARD_COUNT: usize = 6;
pub const HOME_CARD_TOP: i32 = 620;
pub const HOME_CARD_STRIDE: i32 = 380;
pub const HOME_CARD_HEIGHT: i32 = 300;
pub const HOME_CONTENT_TOP: i32 = 560;
pub const HOME_CONTENT_BOTTOM: i32 = 2140;
pub const HOME_SCROLL_MAX: i32 = 700;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contact {
    pub x: u16,
    pub y: u16,
    pub id: u8,
}

#[derive(Clone, Copy)]
pub struct TouchReport {
    contacts: [Contact; MAX_CONTACTS],
    pub count: usize,
}

impl TouchReport {
    pub const fn new() -> Self {
        Self { contacts: [Contact { x: 0, y: 0, id: 0 }; MAX_CONTACTS], count: 0 }
    }

    pub fn contact(&self, index: usize) -> Contact {
        self.contacts[index.min(MAX_CONTACTS - 1)]
    }

    pub fn set(&mut self, index: usize, contact: Contact) {
        if index < MAX_CONTACTS {
            self.contacts[index] = contact;
            self.count = self.count.max(index + 1);
        }
    }

    pub fn find(&self, id: u8) -> Option<Contact> {
        let mut index = 0;
        while index < self.count {
            if self.contacts[index].id == id {
                return Some(self.contacts[index]);
            }
            index += 1;
        }
        None
    }

    pub fn changed(&self, other: &Self) -> bool {
        self.count != other.count || {
            let mut changed = false;
            for left in self.contacts.iter().take(self.count) {
                match other.find(left.id) {
                    Some(right) if left.x == right.x && left.y == right.y => {}
                    _ => changed = true,
                }
            }
            changed
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    System,
    Display,
    Storage,
    Touch,
    Radios,
    Sensors,
}

impl Page {
    fn from_home_card(index: usize) -> Self {
        match index {
            0 => Self::System,
            1 => Self::Display,
            2 => Self::Storage,
            3 => Self::Touch,
            4 => Self::Radios,
            _ => Self::Sensors,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrailPoint {
    pub x: u16,
    pub y: u16,
    pub id: u8,
}

pub struct Shell {
    pub report: TouchReport,
    pub page: Page,
    pub scroll: i32,
    pub primary: Option<u8>,
    pub taps: u32,
    pub drags: u32,
    pub available: bool,
    moved: bool,
    start: Contact,
    last: Contact,
    scroll_origin: i32,
    trail: [TrailPoint; TRAIL_CAPACITY],
    trail_len: usize,
    trail_next: usize,
}

impl Shell {
    pub const fn new() -> Self {
        Self {
            report: TouchReport::new(),
            page: Page::Home,
            scroll: 0,
            primary: None,
            taps: 0,
            drags: 0,
            available: false,
            moved: false,
            start: Contact { x: 0, y: 0, id: 0 },
            last: Contact { x: 0, y: 0, id: 0 },
            scroll_origin: 0,
            trail: [TrailPoint { x: 0, y: 0, id: 0 }; TRAIL_CAPACITY],
            trail_len: 0,
            trail_next: 0,
        }
    }

    #[cfg(test)]
    pub fn current_primary(&self) -> Option<Contact> {
        self.primary.and_then(|id| self.report.find(id))
    }

    pub fn trail_len(&self) -> usize {
        self.trail_len
    }

    /// Return trail points from oldest to newest, including after release.
    pub fn trail_point(&self, index: usize) -> Option<TrailPoint> {
        if index >= self.trail_len {
            return None;
        }
        let first = if self.trail_len == TRAIL_CAPACITY { self.trail_next } else { 0 };
        Some(self.trail[(first + index) % TRAIL_CAPACITY])
    }

    pub fn pressed_home_card(&self) -> Option<usize> {
        if self.page != Page::Home || self.moved {
            return None;
        }
        self.primary.and_then(|id| self.report.find(id)).and_then(|contact| self.home_card(contact))
    }

    pub fn update(&mut self, mut report: TouchReport, available: bool) -> bool {
        let old = self.report;
        if !available {
            report.count = 0;
        }
        let changed = report.changed(&old) || available != self.available;
        if !changed {
            return false;
        }
        self.available = available;

        // An I2C error cancels a gesture; it must never synthesize a tap.
        if !available {
            self.report = report;
            self.primary = None;
            self.moved = false;
            return true;
        }

        let old_primary = self.primary;
        let next = old_primary
            .and_then(|id| report.find(id))
            .or_else(|| (report.count != 0).then(|| report.contact(0)));
        let mut destination = None;

        match next {
            None => {
                if old_primary.is_some() {
                    if self.moved {
                        self.drags = self.drags.saturating_add(1);
                    } else {
                        self.taps = self.taps.saturating_add(1);
                        if old.count == 1 {
                            destination = self.activation(self.last);
                        }
                    }
                }
                self.primary = None;
                self.moved = false;
            }
            Some(current) => {
                if old_primary != Some(current.id) {
                    // A new gesture starts with a clean trail. Switching the
                    // primary after a partial multi-touch release is not a tap.
                    if old_primary.is_none() {
                        self.moved = false;
                        self.clear_trail();
                    } else {
                        self.moved = true;
                    }
                    if report.count > 1 {
                        self.moved = true;
                    }
                    self.start = current;
                    self.last = current;
                    self.scroll_origin = self.scroll;
                    self.push_trail(current);
                } else {
                    if old.count > 1 || report.count > 1 {
                        self.moved = true;
                        // Do not jump when entering or leaving a multi-touch gesture.
                        self.start = current;
                        self.scroll_origin = self.scroll;
                    } else {
                        let dx = current.x as i32 - self.start.x as i32;
                        let dy = current.y as i32 - self.start.y as i32;
                        if dx * dx + dy * dy > 144 {
                            self.moved = true;
                        }
                        if self.moved && self.page == Page::Home {
                            self.scroll = (self.scroll_origin + self.start.y as i32
                                - current.y as i32)
                                .clamp(0, HOME_SCROLL_MAX);
                        }
                    }
                    let dx = current.x as i32 - self.last.x as i32;
                    let dy = current.y as i32 - self.last.y as i32;
                    if self.moved && dx * dx + dy * dy > 25 {
                        self.push_trail(current);
                    }
                }
                self.last = current;
                self.primary = Some(current.id);
            }
        }

        self.report = report;
        if let Some(page) = destination {
            self.page = page;
            self.scroll = 0;
            self.scroll_origin = 0;
            self.clear_trail();
        }
        true
    }

    fn activation(&self, contact: Contact) -> Option<Page> {
        if self.page == Page::Home {
            self.home_card(contact).map(Page::from_home_card)
        } else if (64..400).contains(&(contact.x as i32))
            && (48..180).contains(&(contact.y as i32))
        {
            Some(Page::Home)
        } else {
            None
        }
    }

    fn home_card(&self, contact: Contact) -> Option<usize> {
        if self.page != Page::Home
            || !(64..1016).contains(&(contact.x as i32))
            || !(HOME_CONTENT_TOP..HOME_CONTENT_BOTTOM).contains(&(contact.y as i32))
        {
            return None;
        }
        let content_y = contact.y as i32 + self.scroll;
        let relative = content_y - HOME_CARD_TOP;
        if relative < 0 {
            return None;
        }
        let index = (relative / HOME_CARD_STRIDE) as usize;
        (index < HOME_CARD_COUNT && relative % HOME_CARD_STRIDE < HOME_CARD_HEIGHT)
            .then_some(index)
    }

    fn clear_trail(&mut self) {
        self.trail_len = 0;
        self.trail_next = 0;
    }

    fn push_trail(&mut self, contact: Contact) {
        self.trail[self.trail_next] = TrailPoint { x: contact.x, y: contact.y, id: contact.id };
        self.trail_next = (self.trail_next + 1) % TRAIL_CAPACITY;
        self.trail_len = (self.trail_len + 1).min(TRAIL_CAPACITY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contact(id: u8, x: u16, y: u16) -> Contact {
        Contact { id, x, y }
    }

    fn report(contacts: &[Contact]) -> TouchReport {
        let mut report = TouchReport::new();
        for (index, contact) in contacts.iter().copied().enumerate() {
            report.set(index, contact);
        }
        report
    }

    fn tap(shell: &mut Shell, point: Contact) {
        assert!(shell.update(report(&[point]), true));
        assert!(shell.update(report(&[]), true));
    }

    #[test]
    fn tap_opens_a_card_and_back_returns_home() {
        let mut shell = Shell::new();
        tap(&mut shell, contact(3, 300, 700));
        assert_eq!(shell.page, Page::System);
        assert_eq!(shell.taps, 1);
        tap(&mut shell, contact(4, 200, 100));
        assert_eq!(shell.page, Page::Home);
        assert_eq!(shell.taps, 2);
    }

    #[test]
    fn header_and_footer_do_not_activate_hidden_cards() {
        let mut shell = Shell::new();
        tap(&mut shell, contact(1, 300, 500));
        tap(&mut shell, contact(2, 300, 2180));
        assert_eq!(shell.page, Page::Home);
        assert_eq!(shell.taps, 2);
    }

    #[test]
    fn vertical_drag_scrolls_and_survives_release() {
        let mut shell = Shell::new();
        shell.update(report(&[contact(2, 900, 1700)]), true);
        shell.update(report(&[contact(2, 900, 1500)]), true);
        shell.update(report(&[contact(2, 900, 1100)]), true);
        assert_eq!(shell.scroll, 600);
        assert!(shell.trail_len() >= 3);
        shell.update(report(&[]), true);
        assert_eq!(shell.page, Page::Home);
        assert_eq!(shell.drags, 1);
        assert_eq!(shell.taps, 0);
        assert!(shell.trail_len() >= 3);
    }

    #[test]
    fn scrolling_is_clamped_in_both_directions() {
        let mut shell = Shell::new();
        shell.update(report(&[contact(1, 900, 1700)]), true);
        shell.update(report(&[contact(1, 900, 0)]), true);
        assert_eq!(shell.scroll, HOME_SCROLL_MAX);
        shell.update(report(&[contact(1, 900, 2300)]), true);
        assert_eq!(shell.scroll, 0);
    }

    #[test]
    fn hit_testing_accounts_for_scroll() {
        let mut shell = Shell::new();
        shell.scroll = HOME_SCROLL_MAX;
        tap(&mut shell, contact(8, 300, 1820));
        assert_eq!(shell.page, Page::Sensors);
        assert_eq!(shell.scroll, 0);
    }

    #[test]
    fn multitouch_and_partial_release_never_become_taps() {
        let mut shell = Shell::new();
        let first = contact(3, 300, 700);
        let second = contact(7, 700, 1100);
        shell.update(report(&[first, second]), true);
        shell.update(report(&[second]), true);
        assert_eq!(shell.primary, Some(7));
        shell.update(report(&[]), true);
        assert_eq!(shell.page, Page::Home);
        assert_eq!(shell.taps, 0);
        assert_eq!(shell.drags, 1);
    }

    #[test]
    fn tracking_id_survives_slot_reordering() {
        let mut shell = Shell::new();
        let first = contact(3, 300, 700);
        let second = contact(7, 700, 1100);
        shell.update(report(&[first, second]), true);
        shell.update(report(&[second, contact(3, 300, 900)]), true);
        assert_eq!(shell.primary, Some(3));
        assert_eq!(shell.current_primary(), Some(contact(3, 300, 900)));
    }

    #[test]
    fn input_error_cancels_without_a_ghost_tap() {
        let mut shell = Shell::new();
        shell.update(report(&[contact(1, 300, 700)]), true);
        shell.update(report(&[]), false);
        assert!(!shell.available);
        assert_eq!(shell.primary, None);
        assert_eq!(shell.page, Page::Home);
        assert_eq!(shell.taps, 0);
        assert_eq!(shell.drags, 0);
    }

    #[test]
    fn trail_is_a_chronological_ring_buffer() {
        let mut shell = Shell::new();
        shell.update(report(&[contact(4, 100, 1700)]), true);
        for index in 1..100u16 {
            shell.update(report(&[contact(4, 100 + index * 8, 1700 - index * 10)]), true);
        }
        shell.update(report(&[]), true);
        assert_eq!(shell.trail_len(), TRAIL_CAPACITY);
        let first = shell.trail_point(0).unwrap();
        let last = shell.trail_point(TRAIL_CAPACITY - 1).unwrap();
        assert!(first.x < last.x);
        assert_eq!(last.x, 892);
        assert_eq!(last.y, 710);
    }

    #[test]
    fn unchanged_reports_do_not_request_a_redraw() {
        let mut shell = Shell::new();
        let current = report(&[contact(1, 300, 700)]);
        assert!(shell.update(current, true));
        assert!(!shell.update(current, true));
    }

    #[test]
    fn pressed_card_is_cleared_by_movement() {
        let mut shell = Shell::new();
        shell.update(report(&[contact(1, 300, 700)]), true);
        assert_eq!(shell.pressed_home_card(), Some(0));
        shell.update(report(&[contact(1, 300, 750)]), true);
        assert_eq!(shell.pressed_home_card(), None);
    }
}
