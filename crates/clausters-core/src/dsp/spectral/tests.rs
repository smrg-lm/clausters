use super::*;
use std::f64::consts::TAU as TURN;

const RATE: f64 = 48_000.0;

fn sines(frames: usize, partials: &[(f64, f64)]) -> Vec<f32> {
    (0..frames)
        .map(|i| {
            let t = i as f64 / RATE;
            let sum = |(hz, level): &(f64, f64)| level * (TURN * hz * t).sin();
            partials.iter().map(sum).sum::<f64>() as f32
        })
        .collect()
}

fn hiss(frames: usize, level: f32) -> Vec<f32> {
    let mut noise = WhiteNoise::from_seed(7);
    (0..frames).map(|_| level * noise.next_sample()).collect()
}

fn mixed(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}

/// How far below `of` the difference between the two is, in decibels.
fn below(of: &[f32], got: &[f32]) -> f64 {
    let off: Vec<f32> = of.iter().zip(got).map(|(a, b)| a - b).collect();
    10.0 * (dot(of, of) / dot(&off, &off).max(1e-30)).log10()
}

fn region(start: usize, frames: usize, low: f64, high: f64) -> Region {
    Region {
        start,
        frames,
        low,
        high,
        mask: None,
    }
}

/// The plain multiplication of the cells, which the edits are held against.
fn multiplied(sound: &[f32], region: &Region, gain: f64, size: usize) -> Vec<f32> {
    let cells = Cells::of(region, sound.len(), RATE, size).unwrap();
    let mut on = |_| true;
    let mut gabor = Gabor::new(size, &mut on);
    let level = Level::new(&mut gabor, sound, &cells, &Aim::Gain(gain));
    let mut out = sound.to_vec();
    let origin = cells.origin() as usize;
    for (o, p) in out[origin..].iter_mut().zip(&level.pushed) {
        *o += p;
    }
    out
}

/// How loud a stretch is, in decibels.
fn level_of(sound: &[f32]) -> f64 {
    10.0 * (dot(sound, sound) / sound.len() as f64).log10()
}

/// The energy a region has in a sound.
fn held(sound: &[f32], region: &Region, size: usize) -> f64 {
    let cells = Cells::of(region, sound.len(), RATE, size).unwrap();
    Level::new(
        &mut Gabor::new(size, &mut |_| true),
        sound,
        &cells,
        &Aim::Gain(0.0),
    )
    .held
}

/// **Erasing a partial of two leaves the other as if it had been alone.**
#[test]
fn a_partial_erased_leaves_the_other_clean() {
    let alone = sines(48_000, &[(440.0, 0.3)]);
    let mut both = sines(48_000, &[(440.0, 0.3), (1_200.0, 0.3)]);
    let r = region(8_000, 32_000, 1_000.0, 1_400.0);
    edit(&mut both, RATE, &r, Edit::Erase, 2048).unwrap();
    let middle = 12_000..36_000;
    let clean = below(&alone[middle.clone()], &both[middle]);
    assert!(clean > 50.0, "{clean} dB");
}

/// The transform and its adjoint undo each other, a level left alone is the
/// sound to the bit, and so is what is further than a window from the region.
#[test]
fn what_is_not_edited_is_the_sound_it_was() {
    let sound = hiss(16_384, 0.5);
    let mut on = |_| true;
    let mut gabor = Gabor::new(1024, &mut on);
    let spectrum = Spectrum::of(&mut gabor, &sound, 61, 256);
    let back = spectrum.sound(&mut gabor, sound.len(), 256);
    let middle = 1_024..15_360;
    let off = below(&sound[middle.clone()], &back[middle]);
    assert!(off > 120.0, "{off} dB");

    let r = region(8_000, 1_000, 500.0, 2_000.0);
    let mut same = sound.clone();
    edit(&mut same, RATE, &r, Edit::Gain(0.0), 1024).unwrap();
    assert_eq!(same, sound);
    for what in [Edit::Gain(-20.0), Edit::Erase, Edit::Fill] {
        let mut out = sound.clone();
        edit(&mut out, RATE, &r, what, 1024).unwrap();
        assert_ne!(out, sound);
        assert_eq!(out[..8_000 - 1_024], sound[..8_000 - 1_024], "{what:?}");
        assert_eq!(out[9_000 + 1_024..], sound[9_000 + 1_024..], "{what:?}");
    }
}

/// **A region's level is the one asked for**, down and up, over a short
/// region and over one longer than what its weight is found on.
#[test]
fn a_region_is_left_at_the_level_asked_for() {
    let sound = mixed(&sines(64_000, &[(900.0, 0.2)]), &hiss(64_000, 0.1));
    for frames in [3_000, 60_000] {
        let r = region(2_000, frames, 700.0, 1_500.0);
        let before = held(&sound, &r, 512);
        for db in [-24.0, -6.0, 6.0] {
            let mut out = sound.clone();
            edit(&mut out, RATE, &r, Edit::Gain(db), 512).unwrap();
            let got = 10.0 * (held(&out, &r, 512) / before).log10();
            assert!((got - f64::from(db)).abs() < 1.0, "{got} for {db}");
        }
    }
}

/// **An event louder than what it covers comes out cleaner than by
/// multiplying its cells**, from a region that holds no more than its body,
/// and what is left there is as loud as the noise around it.
#[test]
fn an_event_is_erased_down_to_its_background() {
    let bed = mixed(&sines(32_000, &[(300.0, 0.2)]), &hiss(32_000, 0.02));
    let event: Vec<f32> = (0..32_000)
        .map(|i| {
            let t = (i as f64 - 10_000.0) / 9_600.0;
            let shape = match (0.0..1.0).contains(&t) {
                true => 3.0 * (1.0 - t).powi(2) * (t * 40.0).min(1.0),
                false => 0.0,
            };
            (shape * (TURN * 1_500.0 * i as f64 / RATE).sin()) as f32
        })
        .collect();
    let dirty = mixed(&bed, &event);
    let r = region(9_800, 8_000, 1_420.0, 1_580.0);
    let mut out = dirty.clone();
    edit(&mut out, RATE, &r, Edit::Erase, 2048).unwrap();
    let ours = below(&bed, &out);
    let plain = below(&bed, &multiplied(&dirty, &r, 0.0, 2048));
    assert!(ours > plain + 2.0, "{ours} dB against {plain}");
    let left = 10.0 * (held(&out, &r, 2048) / held(&bed, &r, 2048)).log10();
    assert!(left.abs() < 3.0, "{left} dB of the background's");
}

/// The median level of a region's cells, in decibels.
fn median_of(sound: &[f32], region: &Region, size: usize) -> f64 {
    let cells = Cells::of(region, sound.len(), RATE, size).unwrap();
    let mut on = |_| true;
    let mut gabor = Gabor::new(size, &mut on);
    let mut frame = vec![0.0; size];
    let mut all = Vec::new();
    for col in 0..cells.cols {
        gabor.analyse(sound, cells.at(cells.first + col as i64), &mut frame);
        all.extend((cells.low..=cells.high).map(|bin| power(&frame, bin)));
    }
    10.0 * median(all).unwrap().log10()
}

/// **An erase leaves no hole where the background should stay**: a tone in a
/// box far wider than it leaves the noise there at its level, and so does an
/// erase of noise with nothing in it to take away, over a short region and
/// over one longer than what its weight is found on.
#[test]
fn an_erase_leaves_the_background_in_all_of_its_region() {
    let bed = hiss(120_000, 0.02);
    let tone = sines(120_000, &[(3_000.0, 0.3)]);
    for frames in [30_000, 100_000] {
        let r = region(9_000, frames, 2_650.0, 3_500.0);
        let over: Vec<f32> = (0..120_000)
            .map(|i| match (12_000..6_000 + frames).contains(&i) {
                true => bed[i] + tone[i],
                false => bed[i],
            })
            .collect();
        for (name, sound) in [("tone", &over), ("noise", &bed)] {
            let mut out = sound.clone();
            edit(&mut out, RATE, &r, Edit::Erase, 1024).unwrap();
            let off = median_of(&out, &r, 1024) - median_of(&bed, &r, 1024);
            assert!(off.abs() < 3.0, "{name}, {frames}: {off} dB, the median");
            let off = 10.0 * (held(&out, &r, 1024) / held(&bed, &r, 1024)).log10();
            assert!(off.abs() < 3.0, "{name}, {frames}: {off} dB, the whole");
        }
    }
}

/// **A box over nearly the whole spectrum erases what a stretch of time
/// does**: held notes stay in both, whatever little is left beside the box,
/// and a box close around one of them takes it out.
#[test]
fn a_wide_region_keeps_the_notes_that_go_on_past_it() {
    let notes = sines(48_000, &[(440.0, 0.2), (1_320.0, 0.1), (3_300.0, 0.05)]);
    let held = mixed(&notes, &hiss(48_000, 0.001));
    let left = |low: f64, high: f64, what: std::ops::Range<f64>| {
        let mut out = held.clone();
        edit(
            &mut out,
            RATE,
            &region(18_000, 12_000, low, high),
            Edit::Erase,
            2048,
        )
        .unwrap();
        let within = region(20_000, 8_000, what.start, what.end);
        let level = |sound: &[f32]| {
            let cells = Cells::of(&within, sound.len(), RATE, 2048).unwrap();
            Level::new(
                &mut Gabor::new(2048, &mut |_| true),
                sound,
                &cells,
                &Aim::Gain(0.0),
            )
            .held
        };
        10.0 * (level(&out) / level(&held)).log10()
    };
    let notes = || 300.0..3_500.0;
    let whole = left(0.0, 24_000.0, notes());
    for (low, high) in [(30.0, 23_900.0), (30.0, 24_000.0), (0.0, 20_000.0)] {
        let boxed = left(low, high, notes());
        assert!(
            (boxed - whole).abs() < 1.0,
            "{low}: {boxed} dB, not {whole}"
        );
        assert!(boxed > -3.0, "{low}: {boxed} dB of the notes left");
    }
    let one = left(1_200.0, 1_440.0, 1_200.0..1_440.0);
    assert!(one < -20.0, "{one} dB of the one note");
}

/// **A gap is filled with what goes on past it**: the partials in phase with
/// both its sides, and the noise at its level.
#[test]
fn a_gap_is_filled_from_its_two_sides() {
    let tones = sines(24_000, &[(300.0, 0.2), (707.0, 0.1), (2_511.0, 0.05)]);
    let gap = 12_000..13_200;
    let r = region(gap.start - 512, gap.len() + 1_024, 0.0, 24_000.0);
    let filled = |clean: &[f32]| {
        let mut out = clean.to_vec();
        out[gap.clone()].copy_from_slice(&hiss(gap.len(), 0.8));
        edit(&mut out, RATE, &r, Edit::Fill, 1024).unwrap();
        out
    };
    let out = filled(&tones);
    let clean = below(&tones[gap.clone()], &out[gap.clone()]);
    assert!(clean > 25.0, "{clean} dB");
    let noise = hiss(24_000, 0.1);
    let out = filled(&noise);
    let off = level_of(&out[gap.clone()]) - level_of(&noise[gap.clone()]);
    assert!(off.abs() < 2.5, "{off} dB");
}

/// **A gap selected at its edges is filled as well**, silence or a click in
/// it, and the samples on its two sides are the ones they were.
#[test]
fn a_gap_no_wider_than_what_is_missing_is_filled() {
    let tones = sines(24_000, &[(300.0, 0.2), (707.0, 0.1), (2_511.0, 0.05)]);
    let room = mixed(&tones, &hiss(24_000, 0.05));
    for (name, clean, lost, size) in [
        ("a dropout of 40 ms", &room, vec![0.0; 1_920], 1_024),
        ("a click of 10 ms", &room, hiss(480, 0.9), 1_024),
        ("a dropout under tones", &tones, vec![0.0; 480], 1_024),
    ] {
        let gap = 12_000..12_000 + lost.len();
        let mut out = clean.clone();
        out[gap.clone()].copy_from_slice(&lost);
        let r = region(gap.start, gap.len(), 0.0, 24_000.0);
        edit(&mut out, RATE, &r, Edit::Fill, size).unwrap();
        assert_eq!(out[..gap.start], clean[..gap.start], "{name}");
        assert_eq!(out[gap.end..], clean[gap.end..], "{name}");
        let off = level_of(&out[gap.clone()]) - level_of(&clean[gap.clone()]);
        assert!(off.abs() < 3.0, "{name}: {off} dB");
    }
}

/// A shape inside the box edits its cells alone, and a region shorter than a
/// hop or narrower than a bin is one column or one bin.
#[test]
fn a_shape_edits_its_own_cells() {
    let alone = sines(24_000, &[(3_000.0, 0.3)]);
    let mut both = sines(24_000, &[(3_000.0, 0.3), (1_000.0, 0.3)]);
    // the box holds both partials and the shape its lower half
    let mut mask = Mask::new(2, 8);
    for (col, row) in (0..2).flat_map(|c| (0..4).map(move |r| (c, r))) {
        mask.set(col, row, true);
    }
    let shaped = Region {
        mask: Some(mask),
        ..region(4_000, 16_000, 0.0, 4_000.0)
    };
    edit(&mut both, RATE, &shaped, Edit::Erase, 1024).unwrap();
    let clean = below(&alone[8_000..16_000], &both[8_000..16_000]);
    assert!(clean > 40.0, "{clean} dB");
    let cells = Cells::of(&region(1_000, 10, 990.0, 995.0), 24_000, RATE, 1024).unwrap();
    assert_eq!((cells.first, cells.cols), (4, 1));
    assert_eq!((cells.low, cells.high), (21, 21));
}

#[test]
fn what_cannot_be_edited_says_why() {
    let mut sound = hiss(4_096, 0.1);
    let mut refused = |r: &Region, what, size| edit(&mut sound, RATE, r, what, size).unwrap_err();
    let r = region(0, 4_096, 100.0, 200.0);
    assert!(refused(&r, Edit::Erase, 1000).contains("a power of two"));
    assert!(refused(&region(5_000, 10, 0.0, 1.0), Edit::Erase, 1024).contains("no samples"));
    let above = region(0, 4_096, 30_000.0, 40_000.0);
    assert!(refused(&above, Edit::Erase, 1024).contains("above 24000 Hz"));
    let empty = Region {
        mask: Some(Mask::new(4, 4)),
        ..r.clone()
    };
    assert!(refused(&empty, Edit::Erase, 1024).contains("no cell"));
    let mut long = hiss(600 * 64, 0.1);
    let r = region(0, 600 * 64, 0.0, 24_000.0);
    let refused = edit(&mut long, RATE, &r, Edit::Fill, 256).unwrap_err();
    assert!(refused.contains("at most"), "{refused}");
}

/// **A line drawn by hand is the cells inside it, and a brush the cells it
/// passed over**, each read on the axis it was drawn on.
#[test]
fn a_shape_is_the_cells_it_covers() {
    let centers = |n: usize| (0..n).map(|i| i as f64 + 0.5).collect::<Vec<_>>();
    let (xs, ys) = (centers(8), centers(6));
    // a triangle under the diagonal
    let mask = Mask::of_line(&[(0.0, 0.0), (6.0, 0.0), (0.0, 6.0)], &xs, &ys);
    for (col, row) in (0..8).flat_map(|c| (0..6).map(move |r| (c, r))) {
        assert_eq!(mask.get(col, row), col + row + 1 < 6, "{col} {row}");
    }
    // one that crosses itself leaves out what it goes around twice
    let bow = [(0.0, 0.0), (8.0, 6.0), (8.0, 0.0), (0.0, 6.0)];
    let mask = Mask::of_line(&bow, &xs, &ys);
    assert!(mask.get(0, 2) && mask.get(7, 2) && !mask.get(4, 0));
    assert!(Mask::of_line(&[(1.0, 1.0)], &xs, &ys).is_empty());

    let mask = Mask::of_stroke(&[(1.0, 2.5), (6.0, 2.5)], (1.0, 1.0), &xs, &ys);
    assert!((1..6).all(|col| mask.get(col, 2)) && mask.get(3, 1) && mask.get(3, 3));
    assert!(!mask.get(3, 4) && !mask.get(7, 2));
    let thin = Mask::of_stroke(&[(3.2, 4.1)], (0.0, 0.0), &xs, &ys);
    assert!(thin.count() == 1 && thin.get(3, 4) || thin.get(3, 3));
}

/// **A region isolated is what taking it down took out**: the two are the
/// sound again, it is silent further than a window from the region, holds the
/// energy the region has, and is nearer to the event the region is drawn
/// around than its cells alone transformed back.
#[test]
fn a_region_isolated_is_what_was_taken_out() {
    let bed = mixed(&sines(32_000, &[(300.0, 0.2)]), &hiss(32_000, 0.02));
    let event: Vec<f32> = (0..32_000)
        .map(|i| {
            let t = (i as f64 - 10_000.0) / 9_600.0;
            let shape = match (0.0..1.0).contains(&t) {
                true => 3.0 * (1.0 - t).powi(2) * (t * 40.0).min(1.0),
                false => 0.0,
            };
            (shape * (TURN * 1_500.0 * i as f64 / RATE).sin()) as f32
        })
        .collect();
    let dirty = mixed(&bed, &event);
    let r = region(9_800, 8_000, 1_420.0, 1_580.0);
    let (mut alone, mut without) = (dirty.clone(), dirty.clone());
    edit(&mut alone, RATE, &r, Edit::Isolate, 2048).unwrap();
    edit(&mut without, RATE, &r, Edit::Gain(-60.0), 2048).unwrap();
    let whole = below(&dirty, &mixed(&alone, &without));
    assert!(whole > 100.0, "{whole} dB");
    assert!(alone[..9_800 - 2_048].iter().all(|v| *v == 0.0));
    assert!(alone[17_800 + 2_048..].iter().all(|v| *v == 0.0));

    let energy = 10.0 * (dot(&alone, &alone) / held(&dirty, &r, 2048)).log10();
    assert!(energy.abs() < 0.5, "{energy} dB");
    let cells = multiplied(&dirty, &r, 0.0, 2048);
    let plain: Vec<f32> = dirty.iter().zip(&cells).map(|(a, b)| a - b).collect();
    let (ours, plain) = (below(&event, &alone), below(&event, &plain));
    assert!(ours > plain + 6.0, "{ours} against {plain} dB");
}

/// **An edit says how far it is as it is made**, never going back, and one let
/// go of in its middle stops there with the sound as it was, whichever edit it
/// is and however long its region.
#[test]
fn an_edit_is_followed_and_let_go_of_in_its_middle() {
    let sound = mixed(&hiss(30_000, 0.1), &sines(30_000, &[(1_000.0, 0.5)]));
    let short = region(20_000, 200, 500.0, 2_000.0);
    let long = region(2_000, 26_000, 500.0, 2_000.0);
    for (over, edit) in [
        (&short, Edit::Gain(-20.0)),
        (&long, Edit::Gain(-20.0)),
        (&long, Edit::Erase),
        (&long, Edit::Isolate),
        (&short, Edit::Fill),
    ] {
        let mut told = vec![0.0];
        let mut samples = sound.clone();
        edit_while(&mut samples, RATE, over, edit, 512, &mut |at| {
            told.push(at);
            true
        })
        .unwrap();
        assert!(samples != sound, "{edit:?}");
        assert!(told.is_sorted(), "{edit:?}");
        assert!(
            told.windows(2).all(|w| w[1] - w[0] < 0.4),
            "{edit:?}: {told:?}"
        );
        let mut samples = sound.clone();
        let mut looks = 0;
        let ended = edit_while(&mut samples, RATE, over, edit, 512, &mut |_| {
            looks += 1;
            looks < told.len() / 2
        });
        assert_eq!(ended.unwrap_err(), CALLED_OFF, "{edit:?}");
        assert_eq!(looks, told.len() / 2, "{edit:?}: nothing more once let go");
        assert!(samples == sound, "{edit:?}");
    }
}
