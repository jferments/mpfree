//! The Grain tool's Original (sampler step 21): the kit's view built with
//! one granular layer played as Gate plays it, to compare with its grains.
//! The project is left as it is, so nothing is saved and nothing is undone.

use mpfree_sampler::engine::{Engine, EngineView, Event};
use mpfree_sampler::model::*;
use mpfree_sampler::warp::Warps;

const RATE: u32 = 44_100;
const BLOCK: usize = 128;

/// A stereo saw chord, half a second.
fn chord() -> Source {
    let n = RATE as usize / 2;
    let saw = |hz: f32, i: usize| ((i as f32 * hz / RATE as f32) % 1.0) * 2.0 - 1.0;
    let data = (0..n)
        .flat_map(|i| [0.3 * saw(110.0, i), 0.3 * saw(165.0, i)])
        .collect();
    Source::new("chord", RATE, 2, data).unwrap()
}

/// Pads 0 and 1 play the chord as grains; pad 1 has a second layer, plain.
fn project() -> Project {
    let s = chord();
    let mut p = Project::new();
    p.add_source(s.clone());
    let mut r = Region::whole(&s);
    r.mode = PlayMode::Granular;
    r.grain.pitch = 7.0;
    for pad in 0..2 {
        let mut x = Pad::new("chord", Layer::new(r.clone()));
        if pad == 1 {
            x.layers.push(Layer::new(Region::whole(&s)));
        }
        p.set_pad(pad, Some(x), None).unwrap();
    }
    p
}

/// Pad `pad` hit and held for `blocks` blocks: the left side.
fn play(view: EngineView, pad: u8, blocks: usize) -> Vec<f32> {
    let mut e = Engine::new(RATE, 8);
    e.set_view(view);
    e.apply(Event::NoteOn { pad, velocity: 100 });
    let mut out = Vec::new();
    for _ in 0..blocks {
        let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        e.render(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

fn plain(p: &Project, at: Option<(usize, usize)>) -> EngineView {
    EngineView::build_with_take_plain(p, RATE, &mut Warps::new(120.0), None, at)
}

#[test]
fn original_plays_the_layer_as_gate_and_leaves_the_project_alone() {
    let p = project();
    let before = p.clone();
    // As Gate plays it: the same sound as the region set to Gate.
    let mut gate = p.clone();
    gate.edit_pad(0, None, |pd| pd.layers[0].region.mode = PlayMode::Gate)
        .unwrap();
    let want = play(EngineView::build(&gate, RATE), 0, 40);
    assert!(want.iter().any(|v| v.abs() > 0.05), "the gate plays");
    assert_eq!(play(plain(&p, Some((0, 0))), 0, 40), want);
    // Not the grains.
    let grains = play(plain(&p, None), 0, 40);
    assert_ne!(grains, want);
    // Another pad keeps its grains; nothing on the project moved.
    assert_eq!(
        play(plain(&p, Some((0, 0))), 1, 40),
        play(plain(&p, None), 1, 40)
    );
    assert_eq!(
        p.pad(0).unwrap().layers[0].region,
        before.pad(0).unwrap().layers[0].region
    );
    assert_eq!(p.pad(0).unwrap().layers[0].region.mode, PlayMode::Granular);
}

#[test]
fn original_on_a_layer_that_isnt_granular_changes_nothing() {
    let p = project();
    // Pad 1's second layer plays plainly already.
    assert_eq!(
        play(plain(&p, Some((1, 1))), 1, 40),
        play(plain(&p, None), 1, 40)
    );
}
