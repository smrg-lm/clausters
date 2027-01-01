//! Generic server compensation, independent of the def and plugin families.
use clausters::dsp::compensation::{AnalyzedNode, Plan, analyze};
use clausters::dsp::{BusUsage, ProcessCtx, StageMask};
use clausters::node::{AddAction, Group, SynthNode};
use clausters::server::engine::{BLOCK_SIZE, Cmd, engine_pair_with_workers};

#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

struct Processor {
    inputs: Vec<usize>,
    output: usize,
    history: Vec<f32>,
    cursor: usize,
    time: usize,
    replace: bool,
}
impl Processor {
    fn new(inputs: &[usize], output: usize, latency: usize, replace: bool) -> Self {
        Self {
            inputs: inputs.to_vec(),
            output,
            history: vec![0.0; latency],
            cursor: 0,
            time: 0,
            replace,
        }
    }
    fn usage(&self) -> BusUsage {
        let mut result = BusUsage::default();
        for &bus in &self.inputs {
            result.mark_bus(bus, true, false);
        }
        result.mark_bus(self.output, false, true);
        result
    }
}
impl SynthNode for Processor {
    fn process(&mut self, ctx: &mut ProcessCtx) {
        for frame in ctx.offset..ctx.offset + ctx.frames {
            let mut sample = if self.inputs.is_empty() {
                f32::from(self.time.is_multiple_of(256))
            } else {
                self.inputs
                    .iter()
                    .map(|&bus| ctx.buses.audio(bus)[frame])
                    .sum()
            };
            if !self.history.is_empty() {
                std::mem::swap(&mut sample, &mut self.history[self.cursor]);
                self.cursor = (self.cursor + 1) % self.history.len();
            }
            let output = if self.replace {
                unsafe { ctx.buses.audio_replace(self.output) }
            } else {
                unsafe { ctx.buses.audio_mut(self.output) }
            };
            if self.replace {
                output[frame] = sample;
            } else {
                output[frame] += sample;
            }
            self.time += 1;
        }
    }
    fn incarnation(&self) -> u64 {
        42
    }
    fn latency(&self) -> usize {
        self.history.len()
    }
    fn set_control(&mut self, _: u32, _: f32) {}
    fn map_control(&mut self, _: u32, _: i32, _: bool) {}
    fn ugen_count(&self) -> usize {
        1
    }
}

fn run(processors: Vec<Processor>, workers: usize, split: bool, nested: bool) -> Vec<f32> {
    let nodes: Vec<_> = processors
        .iter()
        .enumerate()
        .map(|(i, p)| AnalyzedNode {
            id: i as i32 + 10,
            usage: p.usage(),
            latency: p.latency(),
            automatic: true,
            domain: 1,
            runtime_usage: StageMask::of(&p.usage()),
            identity: i as u64 + 1,
            live: false,
        })
        .collect();
    let report = analyze(&nodes);
    assert!(report.excluded.is_empty(), "{:?}", report.excluded);
    let (mut engine, mut handle) = engine_pair_with_workers(48000.0, 1, workers);
    handle
        .send(Cmd::AddGroup {
            id: 1,
            target: 0,
            action: AddAction::Tail,
            group: Group {
                parallel: true,
                ..Group::with_capacity(16)
            },
        })
        .ok()
        .unwrap();
    if nested {
        for id in [2, 3] {
            handle
                .send(Cmd::AddGroup {
                    id,
                    target: 1,
                    action: AddAction::Tail,
                    group: Group {
                        parallel: true,
                        ..Group::with_capacity(16)
                    },
                })
                .ok()
                .unwrap();
        }
    }
    for (i, processor) in processors.into_iter().enumerate() {
        handle
            .send(Cmd::AddSynth {
                id: i as i32 + 10,
                target: if nested { if i < 2 { 2 } else { 3 } } else { 1 },
                action: AddAction::Tail,
                usage: StageMask::of(&processor.usage()),
                synth: Box::new(processor),
            })
            .ok()
            .unwrap();
    }
    handle
        .send(Cmd::SetCompensation(Box::new(Plan::new(&report))))
        .ok()
        .unwrap();
    if split {
        for sample in [13, 39, 71, 117, 263] {
            handle
                .send(Cmd::Schedule {
                    time: sample,
                    cmds: vec![Cmd::SetControlBus {
                        index: 0,
                        value: 0.0,
                    }],
                })
                .ok()
                .unwrap();
        }
    }
    let mut samples = Vec::new();
    let mut output = [0.0; BLOCK_SIZE];
    for _ in 0..12 {
        assert_no_alloc::assert_no_alloc(|| engine.process_block(&mut output));
        samples.extend_from_slice(&output);
        handle.collect_garbage();
    }
    samples
}
fn impulses(samples: &[f32], delay: usize, amplitude: f32) {
    for (i, &sample) in samples.iter().enumerate() {
        let expected = if i >= delay && (i - delay).is_multiple_of(256) {
            amplitude
        } else {
            0.0
        };
        assert!(
            (sample - expected).abs() < 1e-6,
            "sample {i}: {sample} != {expected}"
        );
    }
}
#[test]
fn writer_contributions_align_before_summing() {
    for workers in [0, 2] {
        for split in [false, true] {
            let samples = run(
                vec![
                    Processor::new(&[], 0, 0, false),
                    Processor::new(&[], 0, 91, false),
                    Processor::new(&[], 0, 7, false),
                ],
                workers,
                split,
                false,
            );
            impulses(&samples, 91, 3.0);
        }
    }
}
#[test]
fn chains_main_inputs_and_sidechains_align_across_nested_groups() {
    for workers in [0, 2] {
        for split in [false, true] {
            let samples = run(
                vec![
                    Processor::new(&[], 4, 17, false),
                    Processor::new(&[], 5, 91, false),
                    Processor::new(&[4, 5], 6, 23, false),
                    Processor::new(&[6], 0, 11, false),
                    Processor::new(&[], 0, 0, false),
                ],
                workers,
                split,
                true,
            );
            impulses(&samples, 125, 3.0);
        }
    }
}
#[test]
fn replace_out_overwrites_the_aligned_contribution() {
    let samples = run(
        vec![
            Processor::new(&[], 0, 0, false),
            Processor::new(&[], 0, 91, true),
            Processor::new(&[], 0, 7, false),
        ],
        2,
        true,
        false,
    );
    impulses(&samples, 91, 2.0);
}
#[test]
fn boundaries_and_capacity_are_reported_without_guessing() {
    let make = |id, automatic, domain, input, output| {
        let mut usage = BusUsage::default();
        if let Some(bus) = input {
            usage.mark_bus(bus, true, false);
        }
        usage.mark_bus(output, false, true);
        AnalyzedNode {
            id,
            usage: usage.clone(),
            latency: 7,
            automatic,
            domain,
            runtime_usage: StageMask::of(&usage),
            identity: id as u64,
            live: false,
        }
    };
    let manual = analyze(&[make(1, false, 0, None, 4), make(2, true, 2, Some(4), 0)]);
    assert!(manual.nodes.is_empty());
    assert_eq!(manual.excluded.len(), 2);
    let crossing = analyze(&[make(1, true, 1, None, 4), make(2, true, 2, Some(4), 0)]);
    assert_eq!(crossing.excluded, [(2, "manual group boundary")]);
    // what only reads a sum changes nothing in it, in another group or in one
    // nobody sorts: what is summed is aligned as with nobody there
    for (automatic, domain) in [(true, 2), (false, 0)] {
        let mut early = make(2, true, 1, None, 4);
        early.latency = 0;
        let read = analyze(&[
            make(1, true, 1, None, 4),
            early,
            make(3, automatic, domain, Some(4), 9),
        ]);
        assert_eq!(read.excluded.len(), 1, "{:?}", read.excluded);
        assert_eq!(read.excluded[0].0, 3);
        assert!(read.nodes.iter().any(|node| node.id == 2), "waits for 1");
    }
    let feedback = analyze(&[make(1, true, 1, Some(5), 4), make(2, true, 1, Some(4), 5)]);
    assert!(feedback.nodes.is_empty());
    // what nobody writes joins no path to another: a device's input, read by
    // one that is compensated and by one that is not
    let input = analyze(&[
        make(1, false, 0, Some(8), 9),
        make(2, true, 1, Some(8), 0),
        make(3, true, 1, None, 0),
    ]);
    assert_eq!(input.excluded, [(1, "manual boundary")]);
    let mut dynamic = make(3, true, 1, None, 7);
    dynamic.usage.dynamic = true;
    let dynamic = analyze(&[make(1, true, 1, None, 0), dynamic]);
    assert!(dynamic.nodes.is_empty());
    let mut long = make(1, true, 1, None, 0);
    long.latency = usize::MAX;
    let capacity = analyze(&[long, make(2, true, 1, None, 0)]);
    assert!(capacity.nodes.is_empty());
    assert!(
        capacity
            .excluded
            .iter()
            .all(|(_, r)| *r == "delay storage capacity")
    );
}

#[cfg(feature = "synth")]
#[path = "../examples/support/compensation_scene.rs"]
mod scene;

#[cfg(feature = "synth")]
#[test]
fn synthdef_convolution_aligns_in_the_same_live_and_offline_graph() {
    use clausters::dsp::buffer::Buffer;
    use clausters::dsp::conv::layout;
    use clausters::dsp::wavetable::GenCommand;
    use clausters::osc::translate::CmdTranslator;
    use clausters::server::render::{RenderConfig, render_to_vec};
    use std::sync::Arc;
    let kernel = GenCommand::PreparePartConv {
        src: Arc::new(Buffer::new(vec![1.0], 1, 1, scene::RATE)),
        fft_size: 512,
    }
    .apply(&Buffer::zeroed(layout::frames(512, 1), 1, scene::RATE));
    let kernel = Arc::new(kernel);
    let config = RenderConfig {
        sample_rate: scene::RATE,
        channels: 1,
        ..RenderConfig::default()
    };
    for automatic in [false, true] {
        let (offline, _) = render_to_vec(&scene::score(automatic), &config).unwrap();
        for workers in [0, 2] {
            let (mut engine, mut handle) = engine_pair_with_workers(scene::RATE as f32, 1, workers);
            handle
                .send(Cmd::SetBuffer {
                    index: 1,
                    buffer: Some(kernel.clone()),
                })
                .ok()
                .unwrap();
            let mut translator = CmdTranslator::new(scene::RATE as f32);
            let mut cmds = Vec::new();
            for message in scene::graph(automatic) {
                if message.addr == "/def_send" {
                    translator.d_recv(&message.args[1..]).unwrap();
                } else {
                    translator.translate(&message, &mut cmds).unwrap();
                }
            }
            let report = translator.dump_graph(1).unwrap();
            assert!(report.contains("compensation (global, samples)"));
            if automatic {
                assert!(report.contains("(0, 256)"), "{report}");
            }
            handle.send_batch(cmds).ok().unwrap();
            let mut live = Vec::new();
            let mut block = [0.0; BLOCK_SIZE];
            for _ in 0..scene::FRAMES / BLOCK_SIZE {
                assert_no_alloc::assert_no_alloc(|| engine.process_block(&mut block));
                live.extend_from_slice(&block);
                handle.collect_garbage();
            }
            assert_eq!(live, offline);
            for (index, &sample) in live.iter().enumerate() {
                let expected = if index == 256 {
                    if automatic { 2.0 } else { 1.0 }
                } else if index == 0 && !automatic {
                    1.0
                } else {
                    0.0
                };
                assert!(
                    (sample - expected).abs() < 1e-5,
                    "sample {index}: {sample} != {expected}"
                );
            }
        }
    }
}

#[test]
fn changed_latency_and_unrelated_topology_publish_without_rt_allocation() {
    let (mut engine, mut handle) = engine_pair_with_workers(48000.0, 1, 2);
    let mut processors = vec![
        Processor::new(&[], 0, 0, false),
        Processor::new(&[], 0, 91, false),
    ];
    let describe = |processors: &[Processor], identities: &[u64]| {
        analyze(
            &processors
                .iter()
                .enumerate()
                .map(|(i, p)| AnalyzedNode {
                    id: i as i32 + 10,
                    usage: p.usage(),
                    latency: p.latency(),
                    automatic: true,
                    domain: 0,
                    runtime_usage: StageMask::of(&p.usage()),
                    identity: identities[i],
                    live: false,
                })
                .collect::<Vec<_>>(),
        )
    };
    let mut report = describe(&processors, &[1, 2]);
    for (i, p) in processors.drain(..).enumerate() {
        handle
            .send(Cmd::AddSynth {
                id: i as i32 + 10,
                target: 0,
                action: AddAction::Tail,
                usage: StageMask::of(&p.usage()),
                synth: Box::new(p),
            })
            .ok()
            .unwrap();
    }
    handle
        .send(Cmd::SetCompensation(Box::new(Plan::new(&report))))
        .ok()
        .unwrap();
    let mut block = [0.0; BLOCK_SIZE];
    assert_no_alloc::assert_no_alloc(|| engine.process_block(&mut block));
    assert!(block.iter().all(|&x| x == 0.0));
    let extra = Processor::new(&[], 8, 0, false);
    report.graph.push((12, 0, StageMask::of(&extra.usage())));
    // No delay spec changes: histories from the first impulse must survive.
    handle
        .send_batch(vec![
            Cmd::AddSynth {
                id: 12,
                target: 0,
                action: AddAction::Tail,
                usage: StageMask::of(&extra.usage()),
                synth: Box::new(extra),
            },
            Cmd::SetCompensation(Box::new(Plan::new(&report))),
        ])
        .ok()
        .unwrap();
    assert_no_alloc::assert_no_alloc(|| engine.process_block(&mut block));
    assert!((block[27] - 2.0).abs() < 1e-6);
    for _ in 0..2 {
        assert_no_alloc::assert_no_alloc(|| engine.process_block(&mut block));
    }
    // A new processor declaration, prepared with the corresponding plan.
    let replacement = Processor::new(&[], 0, 17, false);
    report = describe(
        &[
            Processor::new(&[], 0, 0, false),
            Processor::new(&[], 0, 17, false),
        ],
        &[1, 3],
    );
    report.graph.push((
        12,
        0,
        StageMask::of(&Processor::new(&[], 8, 0, false).usage()),
    ));
    handle
        .send_batch(vec![
            Cmd::RestartSynth {
                id: 11,
                expected: 42,
                synth: Box::new(replacement),
            },
            Cmd::SetCompensation(Box::new(Plan::new(&report))),
        ])
        .ok()
        .unwrap();
    assert_no_alloc::assert_no_alloc(|| engine.process_block(&mut block));
    for (i, &x) in block.iter().enumerate() {
        assert!(
            (x - if i == 17 { 2.0 } else { 0.0 }).abs() < 1e-6,
            "{i}: {x}"
        );
    }
    handle.collect_garbage();
}

#[test]
fn a_future_plan_cannot_compensate_a_different_live_tree() {
    let (mut engine, mut handle) = engine_pair_with_workers(48000.0, 1, 0);
    let dry = Processor::new(&[], 0, 0, false);
    let wet = Processor::new(&[], 0, 91, false);
    let report = analyze(&[
        AnalyzedNode {
            id: 10,
            usage: dry.usage(),
            latency: 0,
            automatic: true,
            domain: 0,
            runtime_usage: StageMask::of(&dry.usage()),
            identity: 1,
            live: false,
        },
        AnalyzedNode {
            id: 11,
            usage: wet.usage(),
            latency: 91,
            automatic: true,
            domain: 0,
            runtime_usage: StageMask::of(&wet.usage()),
            identity: 2,
            live: false,
        },
    ]);
    handle
        .send_batch(vec![
            Cmd::AddSynth {
                id: 10,
                target: 0,
                action: AddAction::Tail,
                usage: StageMask::of(&dry.usage()),
                synth: Box::new(dry),
            },
            Cmd::SetCompensation(Box::new(Plan::new(&report))),
        ])
        .ok()
        .unwrap();
    let mut block = [0.0; BLOCK_SIZE];
    assert_no_alloc::assert_no_alloc(|| engine.process_block(&mut block));
    assert_eq!(
        block[0], 1.0,
        "missing future writer must not delay an existing source"
    );
}

#[cfg(feature = "synth")]
#[test]
fn routing_snapshots_reject_folded_mask_aliases_and_reused_node_ids() {
    use clausters::dsp::AUDIO_LANES;
    use clausters::osc::translate::CmdTranslator;
    use clausters::rosc::{OscMessage, OscType};
    use serde_json::json;
    // past the lanes, so two buses fold into one
    let mut translator = CmdTranslator::with_buses(48000.0, 2 * AUDIO_LANES, 4096);
    let def = json!({"name":"routed", "controls":[{"name":"out","default":4.0}], "ugens":[{"kind":"Impulse","inputs":[{"const":0.0}]},{"kind":"Out","inputs":[{"control":0},{"ugen":0}]}]});
    translator
        .d_recv(&[OscType::Blob(def.to_string().into_bytes())])
        .unwrap();
    // what the routed synth is aligned with, on both of its buses
    let late = json!({"name":"late", "ugens":[
        {"kind":"Impulse","inputs":[{"const":0.0}]},
        {"kind":"FFT","inputs":[{"ugen":0},{"const":1.0}],"fft_size":256},
        {"kind":"IFFT","inputs":[{"ugen":1}]},
        {"kind":"Out","inputs":[{"const":4.0},{"ugen":2}]},
        {"kind":"Out","inputs":[{"const":(4 + AUDIO_LANES) as f64},{"ugen":2}]}]});
    translator
        .d_recv(&[OscType::Blob(late.to_string().into_bytes())])
        .unwrap();
    let message = |addr: &str, args| OscMessage {
        addr: addr.into(),
        args,
    };
    let mut cmds = Vec::new();
    translator
        .translate(
            &message("/group_sortMode", vec![OscType::Int(0), OscType::Int(1)]),
            &mut cmds,
        )
        .unwrap();
    translator
        .translate(
            &message(
                "/synth_new",
                vec![
                    OscType::String("late".into()),
                    OscType::Int(11),
                    OscType::Int(1),
                    OscType::Int(0),
                ],
            ),
            &mut Vec::new(),
        )
        .unwrap();
    translator
        .translate(
            &message(
                "/synth_new",
                vec![
                    OscType::String("routed".into()),
                    OscType::Int(10),
                    OscType::Int(1),
                    OscType::Int(0),
                ],
            ),
            &mut cmds,
        )
        .unwrap();
    let index = cmds
        .iter()
        .position(|c| matches!(c, Cmd::AddSynth { .. }))
        .unwrap();
    let Cmd::AddSynth {
        mut synth, usage, ..
    } = cmds.remove(index)
    else {
        unreachable!()
    };
    let old_plan = cmds
        .into_iter()
        .rev()
        .find_map(|c| {
            if let Cmd::SetCompensation(plan) = c {
                Some(plan)
            } else {
                None
            }
        })
        .unwrap();
    let mut next = Vec::new();
    translator
        .translate(
            &message(
                "/node_set",
                vec![
                    OscType::Int(10),
                    OscType::String("out".into()),
                    OscType::Float((4 + AUDIO_LANES) as f32),
                ],
            ),
            &mut next,
        )
        .unwrap();
    let next_plan = next
        .into_iter()
        .find_map(|c| {
            if let Cmd::SetCompensation(plan) = c {
                Some(plan)
            } else {
                None
            }
        })
        .unwrap();
    // 4 and 4 + AUDIO_LANES occupy the same worker-mask lane. The exact routing snapshot
    // must still prevent an ahead-of-time plan from being used by this node.
    assert_eq!(
        StageMask::of(&{
            let mut u = BusUsage::default();
            u.mark_bus(4 + AUDIO_LANES, false, true);
            u
        }),
        usage
    );
    assert!(old_plan.matches_node(1, 10, synth.as_ref(), usage));
    assert!(!next_plan.matches_node(1, 10, synth.as_ref(), usage));
    synth.set_control(0, (4 + AUDIO_LANES) as f32);
    assert!(!old_plan.matches_node(1, 10, synth.as_ref(), usage));
    assert!(next_plan.matches_node(1, 10, synth.as_ref(), usage));
    let (other, _) = translator.make_synth("routed").unwrap();
    assert!(
        !old_plan.matches_node(1, 10, other.as_ref(), usage),
        "another object cannot inherit the old plan"
    );
}

#[cfg(feature = "synth")]
#[test]
fn last_bus_clamping_is_shared_by_ordering_parallel_masks_and_compensation() {
    use clausters::osc::translate::CmdTranslator;
    use clausters::rosc::{OscMessage, OscType};
    use clausters::server::engine::engine_pair_full;
    use serde_json::json;
    let mut translator = CmdTranslator::with_buses(48000.0, 32, 32);
    let mut cmds = Vec::new();
    let msg = |addr: &str, args| OscMessage {
        addr: addr.into(),
        args,
    };
    translator
        .translate(
            &msg("/group_sortMode", vec![OscType::Int(0), OscType::Int(1)]),
            &mut cmds,
        )
        .unwrap();
    let source = json!({"name":"source","ugens":[{"kind":"Impulse","inputs":[{"const":0.0}]},{"kind":"Out","inputs":[{"const":37.0},{"ugen":0}]}]});
    let reader = json!({"name":"reader","ugens":[{"kind":"In","inputs":[{"const":31.0}]},{"kind":"Out","inputs":[{"const":0.0},{"ugen":0}]}]});
    for def in [source, reader] {
        translator
            .d_recv(&[OscType::Blob(def.to_string().into_bytes())])
            .unwrap();
    }
    // Reader inserted first; the clamped physical dependency must reorder it.
    for (name, id) in [("reader", 10), ("source", 11)] {
        translator
            .translate(
                &msg(
                    "/synth_new",
                    vec![
                        OscType::String(name.into()),
                        OscType::Int(id),
                        OscType::Int(1),
                        OscType::Int(0),
                    ],
                ),
                &mut cmds,
            )
            .unwrap();
    }
    let dump = translator.dump_graph(0).unwrap();
    assert!(dump.contains("reads -  writes 31"), "{dump}");
    let (mut engine, mut handle) =
        engine_pair_full(48000.0, 1, 2, None, 32, 32, Default::default());
    handle.send_batch(cmds).ok().unwrap();
    let mut output = [0.0; BLOCK_SIZE];
    assert_no_alloc::assert_no_alloc(|| engine.process_block(&mut output));
    assert_eq!(output[0], 1.0);
    assert!(output[1..].iter().all(|&x| x == 0.0));
}

/// A node of the analysis: what it reads, what it writes, and whether it
/// replaces what it writes.
fn analyzed(
    id: i32,
    reads: &[usize],
    writes: &[usize],
    replaces: bool,
    latency: usize,
) -> AnalyzedNode {
    let mut usage = BusUsage::default();
    for &bus in reads {
        usage.mark_bus(bus, true, false);
    }
    for &bus in writes {
        if replaces {
            usage.mark_replaced(bus);
        } else {
            usage.mark_bus(bus, false, true);
        }
    }
    AnalyzedNode {
        id,
        latency,
        automatic: true,
        domain: 0,
        runtime_usage: StageMask::of(&usage),
        usage,
        identity: id as u64,
        live: false,
    }
}

/// **An insert is a path like any other**: an effect that reads a bus and
/// replaces it, what it was given kept beside it and mixed back over the bus,
/// delays the dry copy and the track beside it. The same bus summed into by
/// the node that reads it is a feedback path, and stays out.
#[test]
fn an_insert_on_one_bus_is_aligned() {
    let report = analyze(&[
        analyzed(1, &[], &[4], false, 0),
        analyzed(2, &[4], &[5], false, 0),
        analyzed(3, &[4], &[4], true, 91),
        analyzed(4, &[4, 5], &[4], true, 0),
        analyzed(5, &[4], &[0], false, 0),
        analyzed(6, &[], &[0], false, 0),
    ]);
    assert!(report.excluded.is_empty(), "{:?}", report.excluded);
    let spec = |id: i32| report.nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(spec(4).reads, [(4, 0), (5, 91)], "the dry copy waits");
    assert_eq!(spec(6).writes, [(0, 91)], "and so does what is beside it");
    assert_eq!(spec(5).writes, [(0, 0)]);
    assert_eq!((report.late(1), report.late(0)), (91, 0));

    let loops = analyze(&[
        analyzed(1, &[], &[4], false, 0),
        analyzed(3, &[4], &[4], false, 91),
        analyzed(5, &[4], &[0], false, 0),
    ]);
    assert!(loops.nodes.is_empty(), "{:?}", loops.nodes);
}

/// **What is heard live waits for nothing of another path**, and for what is
/// its own as anything does: an input through an effect that is late, its dry
/// copy aligned with it, goes into the mix before a track that is later, and
/// what comes after the mix is in time with the later one.
#[test]
fn what_is_live_is_not_made_late() {
    let plan = |live: bool| {
        let input = AnalyzedNode {
            live,
            ..analyzed(1, &[9], &[4], false, 0)
        };
        analyze(&[
            input,
            analyzed(2, &[4], &[5], false, 0),
            analyzed(3, &[4], &[4], true, 20),
            analyzed(4, &[4, 5], &[4], true, 0),
            analyzed(5, &[4], &[8], false, 0),
            // another track, later
            analyzed(6, &[], &[8], false, 91),
            // the master, and one beside it
            analyzed(7, &[8], &[0], false, 0),
            analyzed(8, &[], &[0], false, 0),
        ])
    };
    for (live, waits) in [(false, 71), (true, 0)] {
        let report = plan(live);
        assert!(report.excluded.is_empty(), "{:?}", report.excluded);
        let spec = |id: i32| report.nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(spec(4).reads, [(4, 0), (5, 20)], "its dry copy waits");
        assert_eq!(spec(5).writes, [(8, waits)], "live: {live}");
        assert_eq!(spec(6).writes, [(8, 0)]);
        assert_eq!(spec(8).writes, [(0, 91)]);
        assert_eq!(report.late(1), 91);
    }
}

/// **A control waits for the sound it is for**: a curve's bus is read as late
/// as the input of the node that reads it, by each its own, and a node nothing
/// reaches late reads it as it is. No sound waits for a control, and one from
/// outside the order is read as it is.
#[test]
fn a_control_is_read_as_late_as_the_sound_it_is_for() {
    let controlled = |mut node: AnalyzedNode, reads: &[usize], writes: &[usize]| {
        for &bus in reads {
            node.usage.mark_control(bus, true, false);
        }
        for &bus in writes {
            node.usage.mark_control(bus, false, true);
        }
        node
    };
    let nodes = |automatic: bool| {
        let curve = AnalyzedNode {
            automatic,
            ..controlled(analyzed(1, &[], &[], false, 0), &[], &[7])
        };
        [
            curve,
            controlled(analyzed(2, &[], &[4], false, 0), &[7], &[]),
            analyzed(3, &[4], &[4], true, 91),
            controlled(analyzed(4, &[4], &[0], false, 0), &[7, 8], &[9]),
            controlled(analyzed(5, &[], &[0], false, 0), &[9], &[]),
        ]
    };
    let report = analyze(&nodes(true));
    let spec = |id: i32| report.nodes.iter().find(|n| n.id == id).unwrap();
    assert_eq!(spec(4).controls, [(7, 91)]);
    assert_eq!(
        (&spec(2).controls[..], &spec(5).controls[..]),
        (&[][..], &[][..])
    );
    assert_eq!(spec(5).writes, [(0, 91)]);
    let report = analyze(&nodes(false));
    let spec = |id: i32| report.nodes.iter().find(|n| n.id == id).unwrap();
    assert!(spec(4).controls.is_empty(), "not of the order");
}

#[cfg(feature = "synth")]
mod commanded {
    use super::*;
    use clausters::osc::translate::CmdTranslator;
    use clausters::rosc::{OscMessage, OscType};

    fn send(t: &mut CmdTranslator, addr: &str, args: &[OscType]) -> Result<Vec<Cmd>, String> {
        let mut cmds = Vec::new();
        let message = OscMessage {
            addr: addr.into(),
            args: args.to_vec(),
        };
        t.translate(&message, &mut cmds).map(|()| cmds)
    }

    fn ints(of: &[i32]) -> Vec<OscType> {
        of.iter().copied().map(OscType::Int).collect()
    }

    fn synth(t: &mut CmdTranslator, name: &str, id: i32, group: i32) -> Vec<Cmd> {
        let mut args = vec![OscType::String(name.into())];
        args.extend(ints(&[id, 1, group]));
        send(t, "/synth_new", &args).unwrap()
    }

    /// Two channels through a spectral chain each, which is one frame late
    /// and not two, and a click with none.
    fn translator() -> CmdTranslator {
        let chain = |bus: f64, at: usize| {
            [
                serde_json::json!({"kind":"FFT","inputs":[{"ugen":0},{"const":1.0}],"fft_size":256}),
                serde_json::json!({"kind":"IFFT","inputs":[{"ugen":at}]}),
                serde_json::json!({"kind":"Out","inputs":[{"const":bus},{"ugen":at + 1}]}),
            ]
        };
        let click = serde_json::json!({"kind":"Impulse","inputs":[{"const":0.0}]});
        let mut late = vec![click.clone()];
        late.extend(chain(0.0, 1));
        late.extend(chain(1.0, 4));
        let out = serde_json::json!({"kind":"Out","inputs":[{"const":0.0},{"ugen":0}]});
        let mut t = CmdTranslator::new(48000.0);
        for (name, ugens) in [("late", late), ("click", vec![click, out])] {
            let def = serde_json::json!({"name": name, "ugens": ugens}).to_string();
            t.d_recv(&[OscType::Blob(def.into_bytes())]).unwrap();
        }
        t
    }

    fn plans(cmds: &[Cmd]) -> usize {
        let plan = |cmd: &&Cmd| matches!(cmd, Cmd::SetCompensation(_));
        cmds.iter().filter(plan).count()
    }

    /// **A group whose order the client says is the signal's is compensated**
    /// with the groups under it, and nothing in it is sorted.
    #[test]
    fn a_group_that_says_its_order_is_compensated() {
        let mut t = translator();
        assert!(send(&mut t, "/group_sortMode", &ints(&[0, 3])).is_err());
        send(&mut t, "/group_new", &ints(&[2, 1, 0])).unwrap();
        synth(&mut t, "click", 10, 2);
        synth(&mut t, "late", 11, 0);
        assert_eq!(t.late(2), 0, "nothing is known of the order");
        let cmds = send(&mut t, "/group_sortMode", &ints(&[0, 2])).unwrap();
        assert_eq!(plans(&cmds), 1);
        assert_eq!(t.late(2), 256, "one frame, whatever the channels");
        let dump = t.dump_graph(0).unwrap();
        assert!(dump.starts_with("group 0 (manual, compensated)"), "{dump}");
        assert!(dump.contains("10 intrinsic 0 inputs [] writers [(0, 256)]"));
        // a manual move is the client's to make there
        send(&mut t, "/node_after", &ints(&[2, 11])).unwrap();
        let cmds = send(&mut t, "/group_sortMode", &ints(&[0, 0])).unwrap();
        assert_eq!((plans(&cmds), t.late(2)), (1, 0));
    }

    /// **A node shorter than its delay is heard whole**: freed while all it
    /// wrote waits, it sounds as it does with nothing late, the length of
    /// the delay after, whether the plan goes on or another replaces it.
    /// What waits under a transport is held by its stop, and is gone once the
    /// transport is put somewhere else.
    #[test]
    fn a_node_freed_is_heard_to_its_end() {
        const LATE: usize = 256;
        let run = |rolling: bool| Cmd::TransportRun {
            transport: 0,
            rolling,
        };
        let heard = |late: bool, replaced: bool, moved: Option<bool>| {
            let mut t = translator();
            let burst = serde_json::json!({"name": "burst", "ugens": [
                {"kind": "Line", "inputs": [{"const": 1.0}, {"const": 0.5}, {"const": 0.002},
                    {"const": 2.0}]},
                {"kind": "Out", "inputs": [{"const": 0.0}, {"ugen": 0}]}]});
            t.d_recv(&[OscType::Blob(burst.to_string().into_bytes())])
                .unwrap();
            let (mut engine, mut handle) = engine_pair_with_workers(48000.0, 1, 0);
            let mut play = |cmds: Vec<Cmd>, blocks: usize| {
                handle.send_batch(cmds).ok().unwrap();
                let mut out = vec![0.0; BLOCK_SIZE * blocks];
                for block in out.chunks_mut(BLOCK_SIZE) {
                    assert_no_alloc::assert_no_alloc(|| engine.process_block(block));
                }
                handle.collect_garbage();
                out
            };
            let mut cmds = send(&mut t, "/group_sortMode", &ints(&[0, 2])).unwrap();
            cmds.extend(send(&mut t, "/group_new", &ints(&[2, 0, 0])).unwrap());
            if moved.is_some() {
                cmds.push(Cmd::TransportGroup {
                    transport: 0,
                    id: 2,
                });
                cmds.push(run(true));
            }
            if late {
                cmds.extend(synth(&mut t, "late", 11, 0));
            }
            // past the click of the late one, which is of no interest here
            play(cmds, 16);
            let mut out = play(synth(&mut t, "burst", 12, 2), 3);
            if let Some(moved) = moved {
                out.extend(play(vec![run(false)], 8));
                if moved {
                    let there = Cmd::TransportLocate {
                        transport: 0,
                        position: 9_600,
                    };
                    play(vec![there], 1);
                }
                out.extend(play(vec![run(true)], 8));
            } else {
                let cmds = if replaced {
                    synth(&mut t, "click", 13, 0)
                } else {
                    Vec::new()
                };
                out.extend(play(cmds, 13));
            }
            out
        };
        let (soon, late) = (heard(false, false, None), heard(true, false, None));
        assert!(soon[95] > 0.5 && soon[128] == 0.0, "freed in two blocks");
        assert_eq!(late[..LATE], [0.0; LATE]);
        assert_eq!(late[LATE..], soon[..soon.len() - LATE]);
        let replaced = heard(true, true, None);
        assert_eq!(replaced[LATE..LATE + 128], soon[..128]);

        let held = heard(true, false, Some(false));
        assert_eq!(held[3 * BLOCK_SIZE..11 * BLOCK_SIZE], [0.0; 8 * BLOCK_SIZE]);
        let sounds = |out: &[f32]| out[11 * BLOCK_SIZE..].iter().any(|x| *x > 0.5);
        assert!(sounds(&held), "it goes on where it was");
        assert!(!sounds(&heard(true, false, Some(true))), "it was elsewhere");
    }

    /// **Where nothing is late nothing is planned**, however many synths come
    /// and go.
    #[test]
    fn a_graph_with_no_latency_makes_no_plan() {
        let mut t = translator();
        send(&mut t, "/group_sortMode", &ints(&[0, 1])).unwrap();
        for id in 10..20 {
            assert_eq!(plans(&synth(&mut t, "click", id, 0)), 0);
        }
        assert_eq!(plans(&send(&mut t, "/node_free", &ints(&[12])).unwrap()), 0);
    }

    /// **An end mark is where what is heard ends**: the transport rolls past
    /// it by what everything is late, and rests on it.
    #[test]
    fn an_end_mark_waits_for_what_is_late() {
        let (mut engine, mut handle) = engine_pair_with_workers(48000.0, 2, 0);
        let mut t = translator();
        let mut cmds = send(&mut t, "/group_sortMode", &ints(&[0, 1])).unwrap();
        cmds.extend(send(&mut t, "/group_new", &ints(&[2, 1, 0])).unwrap());
        cmds.extend(synth(&mut t, "late", 11, 0));
        cmds.extend([
            Cmd::TransportGroup {
                transport: 0,
                id: 2,
            },
            Cmd::TransportEnd {
                transport: 0,
                mark: Some(clausters::server::engine::EndMark {
                    end: 640,
                    back: None,
                }),
            },
            Cmd::TransportRun {
                transport: 0,
                rolling: true,
            },
        ]);
        handle.send_batch(cmds).ok().unwrap();
        let mut block = [0.0; 2 * BLOCK_SIZE];
        let mut furthest = 0;
        for _ in 0..30 {
            assert_no_alloc::assert_no_alloc(|| engine.process_block(&mut block));
            furthest = furthest.max(handle.current_transport_position(0));
            handle.collect_garbage();
        }
        assert!((640 + 128..640 + 256).contains(&furthest), "{furthest}");
        assert_eq!(handle.current_transport_position(0), 640);
    }
}
