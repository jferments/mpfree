//! Perform's folded Record column (the touch usability plan's A8, layout
//! spec 4c): in Perform the Clips grid takes the Record column's room,
//! and the column folds to a tab down the grid's right side that names
//! what it holds and what REC records. A tap anywhere on the tab opens the
//! column again; opened in Perform, the column has a Fold bar at its top
//! that folds it. Both give `Toggle(0)`; the page sends
//! `TimeAction::RecordColumn`, saved with the project.

use mpfree_ui::touch::Press;
use mpfree_ui::{Align, Class, EventKind, Fingers, FontId, PaintCx, Rect, Target, Touch, Widget};

/// The tab's width, folded, and the Fold bar's height, open: Secondary's
/// 48 px (layout spec 1a), as it sets a view up and plays nothing.
pub const FOLD_W: i32 = 48;

/// What the folded tab names, written down it.
pub const FOLD_NAMES: &str = "RECORD · CLIP · CHORDS · TAKES";

/// The folded tab, or the open column's Fold bar.
#[derive(Clone, Debug, Default)]
pub struct FoldTab {
    /// The column is open: this is the bar over it, with Fold ›. Folded,
    /// it is the tab, with ‹ at its top.
    pub open: bool,
    /// What REC records, written down the folded tab under the names:
    /// the armed track and the mode ("Stab · Replace"); empty with no
    /// track armed.
    pub armed: String,
    /// Each finger down on it: it acts when one lifts still on it.
    press: Fingers<Press>,
}

impl PartialEq for FoldTab {
    fn eq(&self, o: &FoldTab) -> bool {
        self.open == o.open && self.armed == o.armed
    }
}

impl FoldTab {
    pub fn new() -> FoldTab {
        FoldTab::default()
    }

    /// The words its target and the control audit name it by.
    pub fn label(&self) -> &'static str {
        if self.open {
            "Fold the Record column"
        } else {
            "Open the Record column"
        }
    }
}

impl Widget for FoldTab {
    fn paint(&self, cx: &mut PaintCx, r: Rect) {
        let t = cx.theme.clone();
        cx.canvas.fill_rect(r, t.bg);
        if self.open {
            // The bar over the open column: Fold ›.
            cx.canvas.fill_round_rect(r, t.round(10), t.raised);
            cx.text(
                FontId::Bold,
                t.sized(mpfree_ui::sizes::TextRole::Label, t.size_small),
                r,
                Align::Center,
                t.text,
                "Fold  ›",
            );
            return;
        }
        // The tab: ‹ at its top, the column's names down it, and what REC
        // records under them.
        cx.canvas.fill_round_rect(r, t.radius, t.surface);
        let top = Rect::new(r.x, r.y + 6, r.w, 36);
        cx.text(FontId::Bold, t.size_body, top, Align::Center, t.text, "‹");
        let names = Rect::new(r.x, top.bottom() + 10, r.w, r.h / 2);
        // Annotations at a bigger Text size (touch A10): the tab is
        // Perform's alone.
        let px = t.sized(mpfree_ui::sizes::TextRole::Annotation, t.size_small);
        let len = cx.text_down(FontId::Bold, px, names, Align::Left, t.text_dim, FOLD_NAMES);
        if self.armed.is_empty() {
            return;
        }
        let dot_y = names.y + len + 22;
        let mid = r.x + r.w / 2;
        cx.canvas
            .fill_round_rect(Rect::new(mid - 5, dot_y, 10, 10), 5, t.bad);
        let words = Rect::new(
            r.x,
            dot_y + 18,
            r.w,
            (r.bottom() - 12 - (dot_y + 18)).max(0),
        );
        cx.text_down(
            FontId::Sans,
            px,
            words,
            Align::Left,
            t.text,
            &format!("Armed: {}", self.armed),
        );
    }

    fn touch(&mut self, f: u64, phase: Touch, x: i32, y: i32, r: Rect) -> Option<EventKind> {
        match phase {
            Touch::Down => {
                self.press.put(f, Press::new(f, r, x, y));
                None
            }
            Touch::Move => None,
            Touch::Up => {
                let p = self.press.take(f)?;
                p.lifted_inside(x, y).then_some(EventKind::Toggle(0))
            }
            Touch::Cancel => {
                self.press.take(f);
                None
            }
        }
    }

    fn targets(&self, r: Rect) -> Vec<Target> {
        vec![Target::tap("fold", 0, self.label(), r)
            .class(Class::Secondary)
            .object("the Record column")]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_that_lifts_on_it_folds_or_opens_and_a_slide_off_does_nothing() {
        let r = Rect::new(1000, 140, FOLD_W, 600);
        let mut f = FoldTab::new();
        assert_eq!(f.touch(1, Touch::Down, 1020, 400, r), None);
        assert_eq!(
            f.touch(1, Touch::Up, 1022, 404, r),
            Some(EventKind::Toggle(0))
        );
        // Slid off before the lift: nothing.
        f.touch(2, Touch::Down, 1020, 400, r);
        f.touch(2, Touch::Move, 900, 400, r);
        assert_eq!(f.touch(2, Touch::Up, 900, 400, r), None);
        // Two fingers: each its own.
        f.touch(3, Touch::Down, 1010, 200, r);
        f.touch(4, Touch::Down, 1030, 600, r);
        assert_eq!(
            f.touch(4, Touch::Up, 1030, 600, r),
            Some(EventKind::Toggle(0))
        );
        assert_eq!(
            f.touch(3, Touch::Up, 1010, 200, r),
            Some(EventKind::Toggle(0))
        );
        // A lift with no press: nothing.
        assert_eq!(f.touch(9, Touch::Up, 1020, 400, r), None);
    }

    #[test]
    fn its_target_says_which_way_it_goes_and_meets_secondary() {
        let r = Rect::new(1000, 140, FOLD_W, 600);
        let mut f = FoldTab::new();
        let t = &f.targets(r)[0];
        assert_eq!(t.label, "Open the Record column");
        assert!(t.rect.w >= Class::Secondary.min_px());
        f.open = true;
        let bar = Rect::new(878, 140, 250, FOLD_W);
        assert_eq!(f.targets(bar)[0].label, "Fold the Record column");
    }
}
