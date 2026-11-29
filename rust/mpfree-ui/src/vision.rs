//! Colour vision previews (touch A9, contrast by meaning): a screen as
//! someone with each common kind of colour blindness sees it, or in grey,
//! for `mpfree --preview DIR --vision NAME` and `--contact-sheet`. A
//! workstation tool: nothing here runs on the MPC.
//!
//! The three kinds are Machado, Oliveira and Fernandes' 2009 model at
//! full strength (protanopia, deuteranopia and tritanopia), applied to
//! linear RGB as the paper does. Grey is the WCAG relative luminance, so
//! two colours that look alike in it have a contrast near 1:1.

/// A kind of colour vision to preview a screen as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vision {
    /// No red cones (about 1 % of men).
    Protan,
    /// No green cones (the most common, about 1 % of men, and more who
    /// see green weakly).
    Deutan,
    /// No blue cones (rare).
    Tritan,
    /// Brightness only: what is left under strong stage light or on a
    /// washed-out screen.
    Grey,
}

impl Vision {
    /// Every kind, in the order the previews list them.
    pub const ALL: [Vision; 4] = [Vision::Protan, Vision::Deutan, Vision::Tritan, Vision::Grey];

    /// The name `--vision` takes.
    pub fn name(self) -> &'static str {
        match self {
            Vision::Protan => "protan",
            Vision::Deutan => "deutan",
            Vision::Tritan => "tritan",
            Vision::Grey => "grey",
        }
    }

    /// The kind `--vision` names (`gray` too).
    pub fn parse(s: &str) -> Option<Vision> {
        match s.trim().to_ascii_lowercase().as_str() {
            "protan" | "protanopia" => Some(Vision::Protan),
            "deutan" | "deuteranopia" => Some(Vision::Deutan),
            "tritan" | "tritanopia" => Some(Vision::Tritan),
            "grey" | "gray" => Some(Vision::Grey),
            _ => None,
        }
    }

    /// Machado 2009, severity 1.0, rows giving linear R, G and B.
    fn matrix(self) -> [[f32; 3]; 3] {
        match self {
            Vision::Protan => [
                [0.152286, 1.052583, -0.204868],
                [0.114503, 0.786281, 0.099216],
                [-0.003882, -0.048116, 1.051998],
            ],
            Vision::Deutan => [
                [0.367322, 0.860646, -0.227968],
                [0.280085, 0.672501, 0.047413],
                [-0.011820, 0.042940, 0.968881],
            ],
            Vision::Tritan => [
                [1.255528, -0.076749, -0.178779],
                [-0.078411, 0.930809, 0.147602],
                [0.004733, 0.691367, 0.303900],
            ],
            Vision::Grey => [
                [0.2126, 0.7152, 0.0722],
                [0.2126, 0.7152, 0.0722],
                [0.2126, 0.7152, 0.0722],
            ],
        }
    }

    /// One colour as this kind of vision sees it.
    pub fn see(self, rgb: [u8; 3]) -> [u8; 3] {
        let lin = rgb.map(|v| linear()[v as usize]);
        let m = self.matrix();
        let row = |r: [f32; 3]| to_srgb(r[0] * lin[0] + r[1] * lin[1] + r[2] * lin[2]);
        [row(m[0]), row(m[1]), row(m[2])]
    }

    /// Packed RGB bytes (as `SoftCanvas::to_rgb` gives), seen this way,
    /// in place.
    pub fn apply(self, rgb: &mut [u8]) {
        for px in rgb.chunks_exact_mut(3) {
            let seen = self.see([px[0], px[1], px[2]]);
            px.copy_from_slice(&seen);
        }
    }
}

/// How much of two looks of one thing (packed RGB, the same size: a
/// control in two states) tells them apart as `vision` sees them (`None`:
/// normal vision): the pixels whose seen colours are a contrast of 1.3:1
/// or more apart, or 48 or more apart in RGB. Under [`ALIKE`] the two
/// read as one state. A ring, an outline or a word that only one of them
/// has counts however small the control, as it should: it is what tells
/// them apart when the colours don't.
pub fn apart(a: &[u8], b: &[u8], vision: Option<Vision>) -> usize {
    assert_eq!(a.len(), b.len(), "two looks of one size");
    let lin = linear();
    let seen = |px: &[u8]| {
        let c = [px[0], px[1], px[2]];
        vision.map_or(c, |v| v.see(c))
    };
    let lum = |c: [u8; 3]| {
        0.2126 * lin[c[0] as usize] + 0.7152 * lin[c[1] as usize] + 0.0722 * lin[c[2] as usize]
    };
    let mut differ = 0usize;
    for (pa, pb) in a.chunks_exact(3).zip(b.chunks_exact(3)) {
        let (x, y) = (seen(pa), seen(pb));
        let (lx, ly) = (lum(x), lum(y));
        let ratio = (lx.max(ly) + 0.05) / (lx.min(ly) + 0.05);
        let dist = x
            .iter()
            .zip(y)
            .map(|(&p, q)| (f32::from(p) - f32::from(q)).powi(2))
            .sum::<f32>()
            .sqrt();
        if ratio >= 1.3 || dist >= 48.0 {
            differ += 1;
        }
    }
    differ
}

/// Under this many pixels apart ([`apart`]), an 8 × 8 mark's worth, two
/// states of a control read as one.
pub const ALIKE: usize = 64;

/// sRGB byte to linear light, from a table of the 256 channel values.
fn linear() -> &'static [f32; 256] {
    static LIN: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LIN.get_or_init(|| {
        std::array::from_fn(|i| {
            let c = i as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}

fn to_srgb(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let c = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::contrast;
    use crate::Color;

    #[test]
    fn grey_keeps_brightness_and_white_and_black_stay() {
        for v in Vision::ALL {
            assert_eq!(v.see([255, 255, 255]), [255, 255, 255], "{v:?}");
            assert_eq!(v.see([0, 0, 0]), [0, 0, 0], "{v:?}");
        }
        let [r, g, b] = Vision::Grey.see([0x3D, 0xDC, 0x97]);
        assert!(r == g && g == b);
        // The same relative luminance, so the contrast with black is kept.
        let before = contrast(Color::rgb(0x3DDC97), Color::rgb(0));
        let after = contrast(Color::rgb(u32::from_be_bytes([0, r, g, b])), Color::rgb(0));
        assert!((before - after).abs() < 0.05, "{before} {after}");
    }

    #[test]
    fn red_and_green_meet_for_red_green_blindness_but_not_blue_yellow() {
        // A pure red and a green of about its brightness: far apart in
        // normal vision, close for protan and deutan, apart for tritan.
        let (red, green) = ([200, 60, 50], [90, 120, 40]);
        let gap = |a: [u8; 3], b: [u8; 3]| {
            a.iter()
                .zip(b)
                .map(|(&x, y)| (f32::from(x) - f32::from(y)).abs())
                .sum::<f32>()
        };
        let normal = gap(red, green);
        let deutan = gap(Vision::Deutan.see(red), Vision::Deutan.see(green));
        let protan = gap(Vision::Protan.see(red), Vision::Protan.see(green));
        let tritan = gap(Vision::Tritan.see(red), Vision::Tritan.see(green));
        assert!(deutan < normal / 2.0, "{deutan} {normal}");
        assert!(protan < normal / 2.0, "{protan} {normal}");
        assert!(tritan > deutan, "{tritan} {deutan}");
    }

    #[test]
    fn a_ring_tells_two_looks_apart_and_a_hue_alone_may_not() {
        // 1,000 pixels of a red cell and of a green one of about its
        // brightness, then the green one with a ring (100 white pixels).
        let cell = |c: [u8; 3], ring: usize| {
            (0..1000)
                .flat_map(|i| if i < ring { [255, 255, 255] } else { c })
                .collect::<Vec<u8>>()
        };
        let (red, green) = (cell([200, 60, 50], 0), cell([90, 120, 40], 0));
        assert!(apart(&red, &green, None) > ALIKE);
        assert!(apart(&red, &green, Some(Vision::Deutan)) < ALIKE);
        let ringed = cell([90, 120, 40], 100);
        assert!(apart(&red, &ringed, Some(Vision::Deutan)) > ALIKE);
        assert!(apart(&red, &ringed, Some(Vision::Grey)) > ALIKE);
    }

    #[test]
    fn a_picked_button_reads_apart_from_one_not_picked_in_every_theme() {
        // A mute or solo, on and off (the state-pair report): the fill and
        // the word's ink change, never only a hue. Known exceptions, with
        // why, until their theme changes.
        use crate::{Align, Canvas, FontId, Fonts, Rect, Role, SoftCanvas, Styled, Theme};
        const KNOWN: &[(&str, &str)] = &[
            // AbleTown's picked orange (#FFAD19, the owner's pick of 22 Nov)
            // is as bright as its grey buttons (#C2C2C2) and both take
            // black words, so in grey a mute on and off differ by hue
            // alone (touch A9 step 4's report, 29 Nov).
            ("abletown", "grey"),
        ];
        let mut found = Vec::new();
        let mut fonts = Fonts::embedded();
        for name in crate::theme::BUILTIN {
            let t = Theme::builtin(name).unwrap();
            let look = |fonts: &mut Fonts, picked: bool| {
                let mut c = SoftCanvas::new(84, 60);
                let mut s = Styled::new(&mut c, &t);
                s.fill_rect(Rect::new(0, 0, 84, 60), t.panel());
                let (fill, ink) = if picked {
                    (t.role(Role::Picked), t.role(Role::OnPicked))
                } else {
                    (t.raised, t.text)
                };
                let r = Rect::new(10, 10, 64, 40);
                s.fill_round_rect(r, 8, fill);
                fonts.draw_in(&mut s, FontId::Bold, 18.0, r, Align::Center, ink, "M");
                c.to_rgb()
            };
            let (off, on) = (look(&mut fonts, false), look(&mut fonts, true));
            for v in Vision::ALL {
                let n = apart(&off, &on, Some(v));
                if n < ALIKE && !KNOWN.contains(&(name, v.name())) {
                    found.push(format!("{name} under {}: {n} pixels apart", v.name()));
                }
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }

    #[test]
    fn names_round_trip() {
        for v in Vision::ALL {
            assert_eq!(Vision::parse(v.name()), Some(v));
        }
        assert_eq!(Vision::parse("Gray"), Some(Vision::Grey));
        assert_eq!(Vision::parse("blue"), None);
    }
}
