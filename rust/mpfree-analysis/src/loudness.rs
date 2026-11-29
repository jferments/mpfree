//! Loudness as people hear it: ITU-R BS.1770-4 integrated loudness in
//! LUFS, the measure streaming services and EBU R128 use. The sound is
//! K-weighted (a high shelf for the head, a high pass under 40 Hz), its
//! power taken in 400 ms blocks overlapping by three quarters, and the
//! blocks gated: under -70 LUFS left out, then under 10 LU below the mean
//! of the rest left out, so a quiet tail or a pause doesn't pull a note's
//! loudness down.
//!
//! The same measure as `mpfree-fxlab`'s `loudness::integrated`, over
//! interleaved `f32` audio of any channel count (each channel weighted 1,
//! as the standard weights left, right and centre), so the sampler can
//! use it without the lab.

/// A direct-form-I biquad run in f64, keeping its state between calls.
#[derive(Clone, Copy, Debug)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 2]) -> Biquad {
        Biquad {
            b,
            a,
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn tick(&mut self, v: f64) -> f64 {
        let y = self.b[0] * v + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [v, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// The K-weighting pair for any rate (the libebur128 derivation, which
/// gives the standard's 48 kHz coefficients exactly).
fn k_weighting(rate: u32) -> [Biquad; 2] {
    let fs = f64::from(rate);
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad::new(
        [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Biquad::new(
        [1.0, -2.0, 1.0],
        [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    [shelf, hp]
}

fn lufs(power: f64) -> f64 {
    -0.691 + 10.0 * power.max(1e-30).log10()
}

/// Integrated loudness in LUFS of `audio` (`channels` interleaved, at
/// `rate`), or `-inf` when nothing in it reaches -70 LUFS. Sound shorter
/// than one 400 ms block is measured as one block.
pub fn integrated(audio: &[f32], channels: usize, rate: u32) -> f64 {
    let ch = channels.max(1);
    let frames = audio.len() / ch;
    if frames == 0 {
        return f64::NEG_INFINITY;
    }
    // Each frame's K-weighted power, summed over the channels.
    let mut filters: Vec<[Biquad; 2]> = (0..ch).map(|_| k_weighting(rate)).collect();
    let power: Vec<f64> = audio
        .chunks_exact(ch)
        .map(|frame| {
            frame
                .iter()
                .zip(filters.iter_mut())
                .map(|(&v, [shelf, hp])| {
                    let y = hp.tick(shelf.tick(f64::from(v)));
                    y * y
                })
                .sum()
        })
        .collect();
    let block = ((0.4 * f64::from(rate)).round() as usize).max(1);
    let step = (block / 4).max(1);
    let mut blocks = Vec::new();
    if frames < block {
        blocks.push(power.iter().sum::<f64>() / frames as f64);
    } else {
        let mut at = 0;
        while at + block <= frames {
            blocks.push(power[at..at + block].iter().sum::<f64>() / block as f64);
            at += step;
        }
    }
    let loud: Vec<f64> = blocks.into_iter().filter(|z| lufs(*z) > -70.0).collect();
    if loud.is_empty() {
        return f64::NEG_INFINITY;
    }
    let gate = lufs(loud.iter().sum::<f64>() / loud.len() as f64) - 10.0;
    let kept: Vec<f64> = loud.into_iter().filter(|z| lufs(*z) > gate).collect();
    lufs(kept.iter().sum::<f64>() / kept.len() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, db: f32, secs: f32, rate: u32, channels: usize) -> Vec<f32> {
        let amp = 10f32.powf(db / 20.0);
        let n = (secs * rate as f32) as usize;
        (0..n)
            .flat_map(|i| {
                let v = amp * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin();
                std::iter::repeat_n(v, channels)
            })
            .collect()
    }

    #[test]
    fn the_ebu_tone_reads_its_level() {
        // EBU Tech 3341 case 1: a stereo 1 kHz sine at -23 dBFS reads
        // -23 LUFS; at 44.1 and 48 kHz alike.
        for rate in [44_100, 48_000] {
            let l = integrated(&sine(1000.0, -23.0, 20.0, rate, 2), 2, rate);
            assert!((l + 23.0).abs() < 0.1, "{rate} Hz: {l:.3} LUFS");
        }
        // One channel carries half the power: 3 dB less.
        let l = integrated(&sine(1000.0, -23.0, 20.0, 48_000, 1), 1, 48_000);
        assert!((l + 26.01).abs() < 0.1, "mono: {l:.3} LUFS");
    }

    #[test]
    fn quiet_tails_and_silence_are_gated_out() {
        let rate = 48_000;
        let tone = sine(1000.0, -20.0, 5.0, rate, 2);
        let alone = integrated(&tone, 2, rate);
        // The same tone with 10 s of silence and a -60 dB tail after it.
        let mut longer = tone.clone();
        longer.extend(std::iter::repeat_n(0.0, 10 * rate as usize * 2));
        longer.extend(sine(1000.0, -60.0, 5.0, rate, 2));
        let with = integrated(&longer, 2, rate);
        // Only the few blocks across the tone's end, partly silent, still
        // pass the gate.
        assert!((alone - with).abs() < 0.2, "{alone:.3} against {with:.3}");
        assert_eq!(integrated(&[0.0; 4800], 2, rate), f64::NEG_INFINITY);
        assert_eq!(integrated(&[], 2, rate), f64::NEG_INFINITY);
    }

    #[test]
    fn a_short_sound_is_one_block() {
        // 100 ms of the -23 dBFS tone: still about -23 LUFS.
        let l = integrated(&sine(1000.0, -23.0, 0.1, 48_000, 2), 2, 48_000);
        assert!((l + 23.0).abs() < 0.3, "{l:.3} LUFS");
    }

    #[test]
    fn low_rumble_counts_for_less() {
        // K-weighting: 30 Hz at the same level reads well under 1 kHz.
        let rate = 48_000;
        let low = integrated(&sine(30.0, -23.0, 10.0, rate, 2), 2, rate);
        assert!(low < -25.0, "{low:.3} LUFS");
    }
}
