//! The contrast check: how readable a drawn screen's text is.
//!
//! [`text_runs`] plays a frame's display list ([`crate::record`]) back and,
//! for every glyph as it is drawn, measures its ink against the pixels it
//! lands on (each pixel under its solid part, before the glyph). Glyphs
//! of one ink on one line, close together, make a run: a label or a value.
//! A run's contrast is its faintest part: the 10th percentile of its ink
//! against each pixel under its glyphs where they cover half or more
//! (touch A9, contrast by meaning). Half a word over a meter or a gradient
//! counts even when the average under it passes, and a word's smoothed
//! edges never do.
//!
//! The app's test (`mpfree-app/tests/theme_contrast.rs`) runs it over every
//! sample screen in every built-in theme. It knows nothing about widgets,
//! so it catches text made unreadable by anything: a fixed colour, a theme
//! colour used on the wrong fill, a see-through panel.

use crate::color::Color;
use crate::geom::Rect;
use crate::record::{replay, Frame, Op, Store};
use crate::roles::over;
use crate::SoftCanvas;

/// Masks taller than this are strokes or pictures, not text.
pub const TEXT_MAX_H: usize = 40;

/// Under this a run is unreadable (WCAG's floor for large text and for
/// lines and controls).
pub const FLOOR: f32 = 3.0;

/// The floor for words anyone reads (WCAG's for normal text): labels,
/// names, values and the faint units and counts beside them. Text drawn
/// see-through ([`Run::faded`]: a control that does nothing as set) keeps
/// [`FLOOR`] (touch A9, contrast by meaning).
pub const WORDS: f32 = 4.5;

/// Which share of a run's pixels may read less than its contrast.
pub const FAINTEST: f32 = 0.10;

/// One run of text as drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    /// Where its first glyph was drawn, and the tallest glyph's height.
    pub x: i32,
    pub y: i32,
    pub h: i32,
    pub glyphs: usize,
    pub ink: Color,
    /// The average colour under its glyphs.
    pub under: Color,
    /// Contrast of its faintest part: the ink (blended as drawn) on each
    /// pixel under its glyphs, the [`FAINTEST`] percentile.
    pub ratio: f32,
}

impl Run {
    /// Drawn see-through: the text of a control that does nothing as set
    /// (`Theme::faded`), held to [`FLOOR`] rather than [`WORDS`].
    pub fn faded(&self) -> bool {
        self.ink.a < 255
    }

    /// The floor this run is held to.
    pub fn floor(&self) -> f32 {
        if self.faded() {
            FLOOR
        } else {
            WORDS
        }
    }
}

/// Relative luminance (WCAG), from a table of the 256 channel values.
fn luminance(c: Color) -> f32 {
    static LIN: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let lin = LIN.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    0.2126 * lin[c.r as usize] + 0.7152 * lin[c.g as usize] + 0.0722 * lin[c.b as usize]
}

/// The [`FAINTEST`] percentile of some contrasts (sorts them).
fn faintest(ratios: &mut [f32]) -> f32 {
    ratios.sort_by(f32::total_cmp);
    ratios[((ratios.len() - 1) as f32 * FAINTEST) as usize]
}

/// The runs of text in a frame that holds everything it draws (the first
/// frame of a page's display list file), in drawing order. A glowing
/// theme's text glow (a blurred copy of the glyph in its ink, drawn just
/// before it) is not text: its glyph is measured against what was under
/// the glow.
pub fn text_runs(frame: &Frame) -> Vec<Run> {
    let mut store = Store::new(usize::MAX / 2);
    store.apply(frame);
    let mut c = SoftCanvas::new(frame.w, frame.h);
    let screen = Rect::new(0, 0, frame.w, frame.h);
    let mut clip = screen;
    let mut runs: Vec<Run> = Vec::new();
    // The open run: its glyph-pixel sums and each pixel's contrast, and
    // where the next glyph may be.
    let mut sums = [0f64; 4];
    let mut ratios: Vec<f32> = Vec::new();
    let mut next_x = i32::MIN;
    // A glyph already measured (before its glow was drawn).
    let mut measured = false;
    for (i, op) in frame.ops.iter().enumerate() {
        match *op {
            Op::Clip(r) => clip = r.intersect(screen),
            Op::Mask { x, y, id, c: ink } => {
                let glyph = |id: u32| store.mask(id).filter(|m| m.h <= TEXT_MAX_H);
                // A glow is followed by its glyph, 2 px in and 4 px smaller.
                let glow_of = match (glyph(id), frame.ops.get(i + 1)) {
                    (
                        Some(g),
                        Some(&Op::Mask {
                            x: gx,
                            y: gy,
                            id: gid,
                            c: gc,
                        }),
                    ) => glyph(gid)
                        .filter(|m| {
                            gc == ink
                                && gx == x + 2
                                && gy == y + 2
                                && m.w + 4 == g.w
                                && m.h + 4 == g.h
                        })
                        .map(|m| (gx, gy, m)),
                    _ => None,
                };
                let target = match glow_of {
                    Some(t) => Some(t),
                    None if measured => {
                        measured = false;
                        None
                    }
                    None => glyph(id).map(|m| (x, y, m)),
                };
                if let Some((x, y, m)) = target {
                    measured = glow_of.is_some();
                    let mut s = [0f64; 4];
                    let mut rs: Vec<f32> = Vec::new();
                    for yy in 0..m.h {
                        for xx in 0..m.w {
                            if m.data[yy * m.w + xx] < 128 {
                                continue;
                            }
                            let (px, py) = (x + xx as i32, y + yy as i32);
                            if !clip.contains(px, py) {
                                continue;
                            }
                            let p = c.pixel(px, py);
                            s[0] += p.r as f64;
                            s[1] += p.g as f64;
                            s[2] += p.b as f64;
                            s[3] += 1.0;
                            let (a, b) = (luminance(over(ink, p)), luminance(p));
                            rs.push((a.max(b) + 0.05) / (a.min(b) + 0.05));
                        }
                    }
                    if s[3] > 0.0 {
                        let joins = runs.last().is_some_and(|r| {
                            r.ink == ink && (r.y - y).abs() < 12 && x >= r.x && x <= next_x
                        });
                        if joins {
                            for i in 0..4 {
                                sums[i] += s[i];
                            }
                            ratios.extend(rs);
                        } else {
                            sums = s;
                            ratios = rs;
                            runs.push(Run {
                                x,
                                y,
                                h: 0,
                                glyphs: 0,
                                ink,
                                under: ink,
                                ratio: 0.0,
                            });
                        }
                        let r = runs.last_mut().unwrap();
                        r.glyphs += 1;
                        r.h = r.h.max(m.h as i32);
                        r.under = Color {
                            r: (sums[0] / sums[3]) as u8,
                            g: (sums[1] / sums[3]) as u8,
                            b: (sums[2] / sums[3]) as u8,
                            a: 255,
                        };
                        r.ratio = faintest(&mut ratios);
                        next_x = x + m.w as i32 + 40;
                    }
                }
            }
            _ => {}
        }
        replay(std::slice::from_ref(op), &store, &mut c);
    }
    runs
}

/// A frame's pixels as drawn: every op played back (the first frame of a
/// page's display list file holds everything it draws).
pub fn frame_pixels(frame: &Frame) -> SoftCanvas {
    let mut store = Store::new(usize::MAX / 2);
    store.apply(frame);
    let mut c = SoftCanvas::new(frame.w, frame.h);
    replay(&frame.ops, &store, &mut c);
    c
}

/// Under this a control doesn't stand out from what is round it: WCAG's
/// floor for the parts of a control you need to see (touch A9, control
/// edges).
pub const EDGE: f32 = 3.0;

/// How well a control drawn in `r` stands out: how far its most visible
/// part (the 99th percentile of its pixels, its edge included) is from
/// the middle colour of a 2 px ring just outside it, or from the middle
/// colour of the control itself, whichever is further. An outline, a
/// label, a symbol or a bright fill lifts it; a box only a shade off the
/// panel (an empty step, an empty clip slot, a slider's track with nothing
/// on it) stays near 1:1 and fades under stage light. The control's own
/// middle counts as well as the ring because a glowing theme lights the
/// gaps of a tight grid with its edges' halo: an edge that stands out from
/// the box it frames still shows where the box is. A control with no ring
/// on the screen measures `None`.
pub fn stands_out(c: &SoftCanvas, r: Rect) -> Option<f32> {
    let screen = Rect::new(0, 0, c.width(), c.height());
    let inner = r.intersect(screen);
    if inner.w <= 0 || inner.h <= 0 {
        return None;
    }
    let middle = |mut px: Vec<f32>| {
        px.sort_by(f32::total_cmp);
        px[px.len() / 2]
    };
    let outer = r.inset(-2);
    let ring: Vec<f32> = (outer.y..outer.bottom())
        .flat_map(|y| (outer.x..outer.right()).map(move |x| (x, y)))
        .filter(|&(x, y)| !r.contains(x, y) && screen.contains(x, y))
        .map(|(x, y)| luminance(c.pixel(x, y)))
        .collect();
    if ring.is_empty() {
        return None;
    }
    let inside: Vec<f32> = (inner.y..inner.bottom())
        .flat_map(|y| (inner.x..inner.right()).map(move |x| (x, y)))
        .map(|(x, y)| luminance(c.pixel(x, y)))
        .collect();
    let (round, own) = (middle(ring), middle(inside.clone()));
    let apart = |a: f32, b: f32| (a.max(b) + 0.05) / (a.min(b) + 0.05);
    let mut ratios: Vec<f32> = inside
        .iter()
        .map(|&l| apart(l, round).max(apart(l, own)))
        .collect();
    ratios.sort_by(f32::total_cmp);
    Some(ratios[((ratios.len() - 1) as f32 * 0.99) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::Recorder;
    use crate::text::{Align, FontId, Fonts};
    use crate::theme::contrast;
    use crate::Canvas;
    use crate::Theme;

    fn frame(draw: impl Fn(&mut Recorder, &mut Fonts)) -> Frame {
        let mut fonts = Fonts::embedded();
        let mut rec = Recorder::new(400, 200);
        rec.begin_frame();
        draw(&mut rec, &mut fonts);
        let mut bytes = Vec::new();
        rec.encode_frame(&mut bytes);
        Frame::decode_all(&bytes).unwrap().remove(0)
    }

    fn label(rec: &mut Recorder, fonts: &mut Fonts, y: i32, ink: Color, s: &str) {
        fonts.draw_in(
            rec,
            FontId::Sans,
            17.0,
            Rect::new(10, y, 380, 30),
            Align::Left,
            ink,
            s,
        );
    }

    #[test]
    fn readable_and_unreadable_labels_are_told_apart() {
        let t = Theme::dark();
        let f = frame(|rec, fonts| {
            rec.fill_rect(Rect::new(0, 0, 400, 200), t.surface);
            label(rec, fonts, 10, t.text, "Readable label");
            label(rec, fonts, 60, t.raised, "Nearly invisible");
            rec.fill_rect(Rect::new(0, 120, 400, 40), Color::rgb(0xFFC145));
            label(rec, fonts, 125, t.bg, "Dark on amber");
        });
        let runs = text_runs(&f);
        assert_eq!(runs.len(), 3, "{runs:?}");
        assert!(runs[0].ratio > 10.0 && runs[0].glyphs > 10, "{:?}", runs[0]);
        assert!(runs[1].ratio < FLOOR, "{:?}", runs[1]);
        assert_eq!(runs[1].under, t.surface);
        assert!(runs[2].ratio > 7.0, "{:?}", runs[2]);
    }

    #[test]
    fn glowing_text_is_measured_against_what_is_under_its_glow() {
        let mut t = Theme::console();
        t.text_glow = 200;
        let f = frame(|rec, fonts| {
            let mut c = crate::Styled::new(rec, &t);
            c.fill_rect(Rect::new(0, 0, 400, 200), Color::rgb(0x020803));
            fonts.draw_in(
                &mut c,
                FontId::Sans,
                17.0,
                Rect::new(10, 10, 380, 30),
                Align::Left,
                t.text,
                "Glowing label",
            );
        });
        let runs = text_runs(&f);
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert!(runs[0].ratio > 10.0, "{:?}", runs[0]);
        // The page under it (console's scanlines darken a row here and
        // there), not the glow.
        let u = runs[0].under;
        assert!(u.r <= 4 && u.g <= 10 && u.b <= 5, "{u:?}");
    }

    #[test]
    fn a_word_half_on_a_light_fill_counts_though_the_average_passes() {
        let f = frame(|rec, fonts| {
            rec.fill_rect(Rect::new(0, 0, 400, 200), Color::rgb(0x000000));
            rec.fill_rect(Rect::new(140, 0, 260, 200), Color::rgb(0xE0E0E0));
            label(
                rec,
                fonts,
                10,
                Color::rgb(0xFFFFFF),
                "Readable here, not there",
            );
        });
        let runs = text_runs(&f);
        assert_eq!(runs.len(), 1, "{runs:?}");
        let r = runs[0];
        // The average under it is dark, and white reads on it...
        assert!(contrast(r.ink, r.under) > WORDS, "{r:?}");
        // ...but the faintest tenth is white on light grey.
        assert!(r.ratio < 1.5, "{r:?}");
    }

    #[test]
    fn see_through_text_is_held_to_the_lower_floor() {
        let t = Theme::dark();
        let f = frame(|rec, fonts| {
            rec.fill_rect(Rect::new(0, 0, 400, 200), t.raised);
            label(rec, fonts, 10, t.text, "Usable");
            label(rec, fonts, 60, t.faded(t.text, t.raised), "Off");
        });
        let runs = text_runs(&f);
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!(runs[0].floor(), WORDS);
        assert!(runs[1].faded() && runs[1].floor() == FLOOR, "{:?}", runs[1]);
        assert!(runs[1].ratio >= FLOOR, "{:?}", runs[1]);
    }

    #[test]
    fn a_box_a_shade_off_the_panel_does_not_stand_out_and_an_outline_lifts_it() {
        let t = Theme::dark();
        let f = frame(|rec, fonts| {
            rec.fill_rect(Rect::new(0, 0, 400, 200), t.surface);
            rec.fill_round_rect(Rect::new(20, 20, 44, 44), 5, t.raised);
            rec.fill_round_rect(Rect::new(100, 20, 44, 44), 5, t.raised);
            rec.stroke_round_rect(Rect::new(100, 20, 44, 44), 5, 1, t.text_dim);
            rec.fill_round_rect(Rect::new(180, 20, 44, 44), 5, t.raised);
            label(rec, fonts, 30, t.text, "");
            fonts.draw_in(
                rec,
                FontId::Bold,
                17.0,
                Rect::new(180, 20, 44, 44),
                Align::Center,
                t.text,
                "+",
            );
        });
        let c = frame_pixels(&f);
        let plain = stands_out(&c, Rect::new(20, 20, 44, 44)).unwrap();
        assert!(plain < EDGE, "{plain}");
        let outlined = stands_out(&c, Rect::new(100, 20, 44, 44)).unwrap();
        assert!(outlined >= EDGE, "{outlined}");
        let marked = stands_out(&c, Rect::new(180, 20, 44, 44)).unwrap();
        assert!(marked >= EDGE, "{marked}");
        assert_eq!(stands_out(&c, Rect::new(500, 20, 44, 44)), None);
    }

    #[test]
    fn an_edge_in_its_own_glow_still_stands_out_from_the_box_it_frames() {
        let t = Theme::dark();
        let f = frame(|rec, _| {
            rec.fill_rect(Rect::new(0, 0, 400, 200), t.surface);
            // A glowing theme's halo fills the gap round the box.
            rec.fill_round_rect(Rect::new(18, 18, 48, 48), 7, t.text_dim.with_alpha(150));
            rec.fill_round_rect(Rect::new(20, 20, 44, 44), 5, t.raised);
            rec.stroke_round_rect(Rect::new(20, 20, 44, 44), 5, 1, t.text_dim);
            // No edge: the halo alone doesn't make the box stand out.
            rec.fill_round_rect(Rect::new(98, 18, 48, 48), 7, t.raised.with_alpha(150));
            rec.fill_round_rect(Rect::new(100, 20, 44, 44), 5, t.raised);
        });
        let c = frame_pixels(&f);
        let framed = stands_out(&c, Rect::new(20, 20, 44, 44)).unwrap();
        assert!(framed >= EDGE, "{framed}");
        let plain = stands_out(&c, Rect::new(100, 20, 44, 44)).unwrap();
        assert!(plain < EDGE, "{plain}");
    }

    #[test]
    fn clipped_away_text_is_not_measured() {
        let f = frame(|rec, fonts| {
            rec.fill_rect(Rect::new(0, 0, 400, 200), Color::rgb(0x101010));
            rec.set_clip(Rect::new(0, 0, 400, 40));
            label(rec, fonts, 100, Color::rgb(0x121212), "Hidden");
        });
        assert!(text_runs(&f).is_empty());
    }
}
