//! Retained ASCII rows for the system panel. Only emit changed cells.
use core::fmt::{self, Write};
#[derive(Clone, Copy)]
struct Row {
    y: usize,
    color: u32,
    cells: [u8; 60],
}
impl Row {
    const EMPTY: Self = Self {
        y: 0,
        color: 0,
        cells: [b' '; 60],
    };
}
struct Text<'a>(&'a mut [u8]);
impl Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let n = self.0.len().min(s.len());
        let (head, tail) = core::mem::take(&mut self.0).split_at_mut(n);
        head.copy_from_slice(&s.as_bytes()[..n]);
        head.make_ascii_uppercase();
        self.0 = tail;
        Ok(())
    }
}
pub struct Rows([Row; 8]);
impl Rows {
    pub const fn new() -> Self {
        Self([Row::EMPTY; 8])
    }
    // Each fixed baseline uses one scale for the lifetime of the screen.
    pub fn update(
        &mut self,
        y: usize,
        color: u32,
        args: fmt::Arguments<'_>,
        mut draw: impl FnMut(usize, u8),
    ) {
        let row = self
            .0
            .iter_mut()
            .find(|r| r.y == y || r.y == 0)
            .expect("system row capacity");
        let mut next = Row {
            y,
            color,
            ..Row::EMPTY
        };
        let _ = Text(&mut next.cells).write_fmt(args);
        for (i, (&old, &new)) in row.cells.iter().zip(&next.cells).enumerate() {
            if old != new || (color != row.color && new != b' ') {
                draw(i, new);
            }
        }
        *row = next;
    }
}

#[cfg(test)]
#[test]
fn dirty_cells_track_shorter_values_and_colors() {
    let mut rows = Rows::new();
    let mut changes = Vec::new();
    for (s, color, want) in [
        ("100%", 1, 4),
        ("100%", 1, 0),
        ("101%", 1, 1),
        ("10%", 1, 2),
        ("10%", 2, 3),
    ] {
        changes.clear();
        rows.update(664, color, format_args!("{}", s), |i, b| {
            changes.push((i, b))
        });
        assert_eq!(changes.len(), want);
        if want == 2 {
            assert_eq!(changes[1], (3, b' '));
        }
    }
}
