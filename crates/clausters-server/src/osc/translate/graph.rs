//! Instancing a GraphDef: `/graph_new`, `/graph_addSlot` and `/graph_newVoice`,
//! and moving a slot to another instance with `/graph_moveSlot`.
//!
//! A GraphDef is a wiring, not a sound: the spec names member defs, the
//! private buses between them and the surface ports a client sets. Building
//! one means allocating those buses and the members' node ids, instantiating
//! each member with its wiring baked into the reserved `out`/`in` controls,
//! and resolving the surface into the (node, control) pairs a port drives.
//!
//! # Two passes, because a member may be another graph
//!
//! A member is one node or a whole nested graph, and a graph's members may be
//! graphs in turn -- which is what lets a track hold clips and a clip hold an
//! effect chain without either of those being a second mechanism. That makes
//! instantiation a **tree**, and a tree cannot be built the way one level was:
//! a child that fails halfway would leave its siblings standing.
//!
//! So it is planned and then built. [`Planned`] is the whole tree with every
//! fallible thing already done -- every def resolved, every synth built, every
//! bus and node id taken -- and holds enough to hand all of it back if any part
//! of the walk fails ([`Planned::release`]). Building it emits commands and
//! cannot fail. The all-or-nothing rule the one-level version had is therefore
//! the same rule, over a tree: **a rejected instantiation leaves the pools
//! exactly as it found them.**
//!
//! The nesting is of authoring and not of execution. A child is a subgroup, its
//! surface is spliced flat into its parent's at resolve time, and the audio
//! thread sees groups and synths as it always did.

use super::*;

/// Result of a GraphDef bus allocation: the symbolic-name -> first-index map,
/// plus the `(first, width)` runs taken from the audio and control pools (in
/// that order), kept so teardown can hand them back.
type GraphBusAlloc = (
    HashMap<String, usize>,
    Vec<(usize, usize)>,
    Vec<(usize, usize)>,
);

/// **What each nested graph of an instance is called** in the tree: its def's
/// name, and where several members are of one def which of them it is, from 0
/// as a bus counts its channels.
fn child_names(def: &GraphDefSpec, children: &[(usize, Planned)]) -> Vec<String> {
    let of = |mi: usize| def.members[mi].def.as_str();
    (children.iter().enumerate())
        .map(|(at, (mi, _))| {
            let same = |kids: &[(usize, Planned)]| {
                kids.iter()
                    .filter(|(other, _)| of(*other) == of(*mi))
                    .count()
            };
            match same(children) {
                1 => of(*mi).to_string(),
                _ => format!("{}:{}", of(*mi), same(&children[..at])),
            }
        })
        .collect()
}

impl CmdTranslator {
    /// The ids of a GraphDef instantiation, all or nothing: the group (auto
    /// when `id_arg` is -1, the client's otherwise) plus one per member. A
    /// shortfall hands back every id it took.
    fn alloc_graph_ids(&mut self, id_arg: i32, members: usize) -> Result<(i32, Vec<i32>), String> {
        let group_id = if id_arg == -1 {
            self.alloc_auto_id()?
        } else if self.mirror.get(id_arg).is_some() {
            // Its members would go into the node that has the id.
            return Err(format!("node id {id_arg} is in use"));
        } else {
            id_arg
        };
        match self.alloc_auto_ids(members) {
            Ok(member_ids) => Ok((group_id, member_ids)),
            Err(e) => {
                if id_arg == -1 {
                    self.release_auto_ids(&[group_id]);
                }
                Err(e)
            }
        }
    }

    /// Hands a failed instantiation's private buses back to their pools.
    fn free_graph_buses(&mut self, audio: &[(usize, usize)], control: &[(usize, usize)]) {
        for &(f, w) in audio {
            let _ = self.graph_audio_buses.release(f as i64, w);
        }
        for &(f, w) in control {
            let _ = self.graph_control_buses.release(f as i64, w);
        }
    }

    /// Allocates a GraphDef's private buses (resolved name -> first index).
    /// On a shortfall it hands back everything it took, so the caller's later
    /// steps stay side-effect-free until this succeeds. Returns the name->index
    /// map plus the `(first, width)` audio and control allocations.
    fn alloc_graph_buses(
        &mut self,
        def: &GraphDefSpec,
        external: &HashMap<String, usize>,
    ) -> Result<GraphBusAlloc, String> {
        let mut bus_index = HashMap::new();
        let mut audio: Vec<(usize, usize)> = Vec::new();
        let mut control: Vec<(usize, usize)> = Vec::new();
        for b in &def.buses {
            // **A bus the caller already has is not allocated here**, and is
            // not reclaimed here either. That is one rule serving two things
            // that turn out to be the same: a nested graph handed its parent's
            // output, and a slot built against the instance's own buses (which
            // is what "wired to the same private buses" has always meant). A
            // graph instantiated on its own is handed nothing and allocates
            // everything, so one def works standalone and nested.
            if let Some(&given) = external.get(b.name.as_str()) {
                bus_index.insert(b.name.clone(), given);
                continue;
            }
            let width = b.channels.max(1);
            let first = match b.rate {
                BusRate::Audio => self.graph_audio_buses.alloc(width),
                BusRate::Control => self.graph_control_buses.alloc(width),
            };
            let Some(first) = first else {
                for (f, w) in audio {
                    let _ = self.graph_audio_buses.release(f as i64, w);
                }
                for (f, w) in control {
                    let _ = self.graph_control_buses.release(f as i64, w);
                }
                return Err("out of private buses for GraphDef".into());
            };
            let first = first as usize;
            match b.rate {
                BusRate::Audio => audio.push((first, width)),
                BusRate::Control => control.push((first, width)),
            }
            bus_index.insert(b.name.clone(), first);
        }
        Ok((bus_index, audio, control))
    }

    /// Instantiates the members at `indices` in `place`, consuming the
    /// pre-built synths and pre-allocated node ids (both parallel to
    /// `indices`): sets each control (bus references resolved against
    /// `bus_index`, `"OUT"` -> bus 0) and applies the `/node_map` wiring. Returns
    /// member index -> node id. Infallible -- the fallible `make_synth` and id
    /// allocation happened in the caller, so an instance is never left
    /// half-built.
    #[allow(clippy::too_many_arguments)]
    fn build_members(
        &mut self,
        def: &GraphDefSpec,
        indices: &[usize],
        built: Vec<(Box<dyn SynthNode>, NodeDef)>,
        ids: Vec<i32>,
        (parent, action): (i32, AddAction),
        bus_index: &HashMap<String, usize>,
        cmds: &mut Vec<Cmd>,
    ) -> HashMap<usize, i32> {
        let mut node_of: HashMap<usize, i32> = HashMap::new();
        for ((&mi, (mut synth, ndef)), node_id) in indices.iter().zip(built).zip(ids) {
            let member = &def.members[mi];
            let mut controls = ndef.control_defaults();
            for (cname, cval) in &member.controls {
                let Some(index) = ndef.control_index(cname) else {
                    continue;
                };
                let value = match cval {
                    ControlValue::Num(v) => *v,
                    // validate() guaranteed the name resolves and the channel
                    // is inside the bus. `OUT` is the hardware, whose first
                    // channel is bus 0.
                    ControlValue::Bus(b) => {
                        let (name, channel) = bus_channel(b);
                        match name {
                            "OUT" => channel as f32,
                            name => (bus_index[name] + channel) as f32,
                        }
                    }
                };
                synth.set_control(index, value);
                if let Some(slot) = controls.get_mut(index as usize) {
                    *slot = value;
                }
            }
            let made = (synth, ndef);
            self.admit_synth(node_id, &member.def, made, controls, parent, action, cmds);
            node_of.insert(mi, node_id);
        }
        // `/node_map` wiring, once every member exists.
        for &mi in indices {
            let node_id = node_of[&mi];
            for (cname, bname) in &def.members[mi].maps {
                let Some(index) = self
                    .node_defs
                    .get(&node_id)
                    .and_then(|d| d.control_index(cname))
                else {
                    continue;
                };
                let bus = bus_index[bname.as_str()] as i32;
                cmds.push(Cmd::MapControl {
                    id: node_id,
                    index,
                    bus,
                    audio: false,
                });
                self.mirror.set_map(node_id, index, bus, false);
            }
            // The maps are reads of the buses they name, which is what the
            // group is sorted by.
            if !def.members[mi].maps.is_empty() {
                self.refresh_usage(node_id);
                let usage = crate::dsp::StageMask::of(&self.mirror.usage_of(node_id));
                cmds.push(Cmd::SetUsage { id: node_id, usage });
            }
        }
        node_of
    }

    /// Resolves the surface ports whose targets are *all* present in `node_of`
    /// or `child_of` -> `(node id, control index, mul, add)`. So passing the
    /// shared maps yields the shared ports and passing a slot's maps yields
    /// that slot's ports (a port never mixes the two -- see `validate`).
    ///
    /// A target on a **nested graph** resolves through that child's own
    /// resolved surface, and the two scalings compose: the outer runs first, so
    /// the pair that lands is `(mul_in*mul_out, mul_in*add_out + add_in)`. What
    /// comes out is flat -- the port of a track that drives a control of a node
    /// three levels down is one `/node_set` like every other.
    fn resolve_ports(
        &self,
        def: &GraphDefSpec,
        node_of: &HashMap<usize, i32>,
        child_of: &HashMap<usize, i32>,
    ) -> ResolvedSurface {
        let mut surface = ResolvedSurface::new();
        for (port, targets) in &def.surface {
            if !targets
                .iter()
                .all(|t| node_of.contains_key(&t.member) || child_of.contains_key(&t.member))
            {
                continue;
            }
            let mut resolved = Vec::new();
            for t in targets {
                if let Some(&child) = child_of.get(&t.member) {
                    let inner = t.port.as_deref().and_then(|p| {
                        self.graph_instances
                            .get(&child)
                            .and_then(|i| i.surface.get(p))
                    });
                    if let Some(inner) = inner {
                        for &(node, index, mul, add) in inner {
                            resolved.push((node, index, mul * t.mul, mul * t.add + add));
                        }
                    }
                    continue;
                }
                let node = node_of[&t.member];
                if let Some(index) = self
                    .node_defs
                    .get(&node)
                    .and_then(|d| d.control_index(&t.control))
                {
                    resolved.push((node, index, t.mul, t.add));
                }
            }
            surface.insert(port.clone(), resolved);
        }
        // **An open member answers every control of the def it was given**
        // (every port, for a GraphDef), as a port of the slot's own; what the
        // surface declares wins.
        for (mi, member) in def.members.iter().enumerate() {
            if !member.open {
                continue;
            }
            if let Some(&node) = node_of.get(&mi)
                && let Some(node_def) = self.node_defs.get(&node)
            {
                let mut index = 0;
                while let Some(name) = node_def.control_name(index) {
                    surface
                        .entry(name.to_string())
                        .or_insert_with(|| vec![(node, index as u32, 1.0, 0.0)]);
                    index += 1;
                }
            }
            if let Some(child) = child_of
                .get(&mi)
                .and_then(|child| self.graph_instances.get(child))
            {
                for (port, targets) in &child.surface {
                    surface
                        .entry(port.clone())
                        .or_insert_with(|| targets.clone());
                }
            }
        }
        surface
    }

    /// Collects the per-instantiation `port value` overrides trailing a
    /// `/graph_new`/`/graph_newVoice`.
    fn port_overrides(rest: &[OscType]) -> Vec<(String, f32)> {
        rest.chunks(2)
            .filter_map(
                |pair| match (pair.first(), pair.get(1).and_then(float_value)) {
                    (Some(OscType::String(port)), Some(value)) => Some((port.clone(), value)),
                    _ => None,
                },
            )
            .collect()
    }
}

/// One instantiation, with every fallible step already done.
///
/// This is what makes a **tree** of graphs all-or-nothing: the whole walk
/// happens here, taking synths, buses and node ids as it goes, and if any part
/// of it fails what has been taken is handed back ([`CmdTranslator::release_plan`])
/// before anything observable has happened. Realizing a plan emits commands and
/// cannot fail.
struct Planned {
    def: Arc<GraphDefSpec>,
    /// The group this instantiation will be, or the node it is when it is
    /// [`alone`](Self::alone).
    group_id: i32,
    /// **Whether the instantiation is its one member**, with no group around
    /// it: a slot that holds one node, or one graph. The member then has the
    /// slot's id and answers the slot's ports.
    alone: bool,
    /// Whether `group_id` came from the auto pool (and so goes back to it on a
    /// failure) rather than from the client.
    owned_group: bool,
    /// The member indices built as nodes here, and their pre-built synths and
    /// ids, parallel to each other.
    def_members: Vec<usize>,
    built: Vec<(Box<dyn SynthNode>, NodeDef)>,
    member_ids: Vec<i32>,
    bus_index: HashMap<String, usize>,
    /// Only the buses this instantiation **allocated**: an external one is the
    /// parent's and is neither taken nor released here.
    audio_buses: Vec<(usize, usize)>,
    control_buses: Vec<(usize, usize)>,
    /// Member index -> the plan of the nested graph it is.
    children: Vec<(usize, Planned)>,
}

impl CmdTranslator {
    /// Hands back everything a plan took: its children first, then its ids and
    /// its buses. Called on the failure of any step of the walk.
    fn release_plan(&mut self, plan: Planned) {
        for (_, child) in plan.children {
            self.release_plan(child);
        }
        if !plan.alone {
            self.release_auto_ids(&plan.member_ids);
        }
        if plan.owned_group {
            self.release_auto_ids(&[plan.group_id]);
        }
        self.free_graph_buses(&plan.audio_buses, &plan.control_buses);
    }

    /// Walks a GraphDef and everything nested in it, taking what building it
    /// will need. `members` picks which members belong to this instantiation --
    /// the shared ones for `/graph_new`, one slot's for `/graph_addSlot` --
    /// and `external` names the buses the caller provides.
    fn plan_instance(
        &mut self,
        name: &str,
        id_arg: i32,
        slot: Option<&str>,
        external: &HashMap<String, usize>,
        depth: usize,
    ) -> Result<Planned, String> {
        if depth > MAX_GRAPH_DEPTH {
            return Err(format!(
                "GraphDef '{name}': nested more than {MAX_GRAPH_DEPTH} deep (a cycle?)"
            ));
        }
        let def = self
            .graph_defs
            .get(name)
            .cloned()
            .ok_or_else(|| format!("GraphDef not found: {name}"))?;
        self.plan_spec(def, id_arg, slot, external, depth)
    }

    /// [`CmdTranslator::plan_instance`] over a spec in hand rather than one
    /// the store holds: what a slot whose open member was given a def is
    /// planned from ([`CmdTranslator::add_slot`]).
    fn plan_spec(
        &mut self,
        def: Arc<GraphDefSpec>,
        id_arg: i32,
        slot: Option<&str>,
        external: &HashMap<String, usize>,
        depth: usize,
    ) -> Result<Planned, String> {
        let mine: Vec<usize> = def
            .members
            .iter()
            .enumerate()
            .filter(|(_, m)| m.slot() == slot)
            .map(|(i, _)| i)
            .collect();
        let def_members: Vec<usize> = mine
            .iter()
            .copied()
            .filter(|&i| def.members[i].kind == MemberKind::Def)
            .collect();
        let graph_members: Vec<usize> = mine
            .iter()
            .copied()
            .filter(|&i| def.members[i].kind == MemberKind::Graph)
            .collect();

        // --- fallible, in the order that leaves least to hand back.
        let mut built = Vec::with_capacity(def_members.len());
        for &mi in &def_members {
            built.push(self.make_synth(&def.members[mi].def)?);
        }
        let (bus_index, audio_buses, control_buses) = self.alloc_graph_buses(&def, external)?;
        // A member that acts on the nodes around it when it ends keeps a group
        // of its own, so what it reaches is the slot and not the instance.
        let alone = slot.is_some()
            && mine.len() == 1
            && !built.first().is_some_and(|(_, def)| def.acts_around());
        let members = if alone { 0 } else { def_members.len() };
        let ids = match self.alloc_graph_ids(id_arg, members) {
            Ok(ids) => ids,
            Err(e) => {
                self.free_graph_buses(&audio_buses, &control_buses);
                return Err(e);
            }
        };
        let (group_id, mut member_ids) = ids;
        if alone && !def_members.is_empty() {
            member_ids.push(group_id);
        }
        let mut plan = Planned {
            def: Arc::clone(&def),
            group_id,
            alone,
            owned_group: id_arg == -1,
            def_members,
            built,
            member_ids,
            bus_index,
            audio_buses,
            control_buses,
            children: Vec::new(),
        };

        // The nested graphs, each handed the buses this one names for it. A
        // failure past here hands back the whole plan, children included.
        for mi in graph_members {
            let member = &def.members[mi];
            let mut given = HashMap::new();
            for (child_bus, value) in &member.controls {
                let index = match value {
                    ControlValue::Bus(b) => {
                        let (bus, channel) = bus_channel(b);
                        if bus == "OUT" {
                            given.insert(child_bus.clone(), channel);
                            continue;
                        }
                        match plan.bus_index.get(bus) {
                            Some(&i) => i + channel,
                            None => {
                                let name = member.def.clone();
                                self.release_plan(plan);
                                return Err(format!(
                                    "member {mi} ('{name}'): unknown internal bus '{b}'"
                                ));
                            }
                        }
                    }
                    ControlValue::Num(v) => *v as usize,
                };
                given.insert(child_bus.clone(), index);
            }
            let id = if plan.alone { plan.group_id } else { -1 };
            match self.plan_instance(&member.def.clone(), id, None, &given, depth + 1) {
                Ok(child) => plan.children.push((mi, child)),
                Err(e) => {
                    self.release_plan(plan);
                    return Err(e);
                }
            }
        }
        Ok(plan)
    }

    /// Names a node this graph made, where it is a group and the name is a
    /// legal one: a name is a way to read the tree, so one that cannot be
    /// given is left out and refuses nothing.
    fn born_named(&mut self, group: i32, name: &str) {
        let _ = self.mirror.set_name(group, &name.replace('/', "-"));
    }

    /// Builds a planned instantiation: the group, its members, its nested
    /// graphs, and the resolved surface. Infallible by construction -- every
    /// fallible step happened in [`CmdTranslator::plan_instance`] -- so an
    /// instance is never left half-built.
    ///
    /// Registers the instance (or, with `slot`, the slot sub-graph) and answers
    /// its group id.
    fn build_plan(
        &mut self,
        plan: Planned,
        parent: i32,
        action: AddAction,
        slot: Option<(i32, &str)>,
        cmds: &mut Vec<Cmd>,
    ) -> i32 {
        let Planned {
            def,
            group_id,
            alone,
            def_members,
            built,
            member_ids,
            bus_index,
            audio_buses,
            control_buses,
            children,
            ..
        } = plan;
        // A slot of one member is that member, where the group would be.
        let place = if alone {
            (parent, action)
        } else {
            self.admit_group(group_id, true, parent, action, cmds);
            (group_id, AddAction::Tail)
        };
        // the instance's own children run side by side, not a slot's
        if def.parallel && slot.is_none() {
            let _ = self.parallel_group(group_id, true, cmds);
        }
        let node_of = self.build_members(
            &def,
            &def_members,
            built,
            member_ids,
            place,
            &bus_index,
            cmds,
        );
        for (mi, node) in &node_of {
            if !alone && def.members.get(*mi).is_some_and(|m| m.ends) {
                self.graph_ends.insert(*node, group_id);
            }
        }
        // The nested graphs, inside this group. Each registers itself, which is
        // what makes its surface reachable when this one's ports resolve.
        let called = child_names(&def, &children);
        let mut child_of = HashMap::new();
        for ((mi, child), name) in children.into_iter().zip(called) {
            let id = self.build_plan(child, place.0, place.1, None, cmds);
            child_of.insert(mi, id);
            if !alone {
                self.born_named(id, &name);
            }
        }
        // what a slot holds is the slot's, until a caller calls it otherwise
        if let Some((_, name)) = slot {
            self.born_named(group_id, &format!("{name}:{group_id}"));
        }
        // **The def's own order, whatever each member is**: the sort keeps the
        // order it finds among members on a cycle (an effect and its blend,
        // both replacing one bus), and the graphs were all added last.
        if !node_of.is_empty() && !child_of.is_empty() {
            let mut declared: Vec<(usize, i32)> = (node_of.iter().chain(&child_of))
                .map(|(mi, id)| (*mi, *id))
                .collect();
            declared.sort_unstable();
            let order = declared.into_iter().map(|(_, id)| id).collect();
            self.put_in_order(group_id, order, cmds);
        }
        self.resort_from(Some(group_id), cmds);
        let mut surface = self.resolve_ports(&def, &node_of, &child_of);
        // **A slot that *is* one graph answers that graph's ports too.** A slot
        // of clips holds one `mt.clip` and nothing else, so the group a caller
        // was handed would otherwise answer only the ports the *parent's* def
        // thought to re-export, and the clip's own surface would be reachable
        // by no id the caller has. Its ports are spliced in rather than
        // replacing anything: an explicit re-export still wins.
        if slot.is_some()
            && node_of.is_empty()
            && let [(_, only)] = child_of.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>()[..]
            && let Some(child) = self.graph_instances.get(&only)
        {
            for (port, targets) in child.surface.clone() {
                surface.entry(port).or_insert(targets);
            }
        }
        let defaults: Vec<(String, f32)> = def
            .defaults
            .iter()
            .filter(|(p, _)| def.port_slot(p) == slot.map(|(_, name)| name))
            .map(|(p, v)| (p.clone(), *v))
            .collect();
        match slot {
            Some((instance, name)) => {
                self.graph_voices.insert(
                    group_id,
                    GraphVoice {
                        instance,
                        slot: name.to_string(),
                        surface,
                        nodes: node_of,
                        children: child_of,
                    },
                );
                if let Some(inst) = self.graph_instances.get_mut(&instance) {
                    inst.voices.insert(group_id);
                }
            }
            None => {
                self.graph_instances.insert(
                    group_id,
                    GraphInstance {
                        def,
                        shared_nodes: node_of,
                        bus_index,
                        audio_buses,
                        control_buses,
                        surface,
                        children: child_of,
                        voices: HashSet::new(),
                    },
                );
            }
        }
        // **A def's own defaults are applied here**, so a nested graph arrives
        // configured the way its author wrote it. Whoever instantiated it
        // applies its overrides afterwards and wins, which is the order a
        // caller expects and the reason this is not the caller's job.
        for (port, value) in defaults {
            self.apply_surface(group_id, &port, value, cmds);
        }
        group_id
    }
}

impl CmdTranslator {
    /// `/graph_new name id action target [port value ...]`: instantiate a
    /// GraphDef as a group holding its **shared** members, with private buses
    /// and a resolved named surface. (Slot members wait for `/graph_addSlot`.)
    /// It expands entirely into existing primitives (a group, member
    /// `/synth_new`s, `/node_map` wiring), so the engine sees nothing new and
    /// RT-safety is untouched. Atomic over the whole nested tree: everything
    /// fallible happens in the plan, before any command or mirror change.
    pub(in crate::osc::translate) fn graph_new(
        &mut self,
        msg: &rosc::OscMessage,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        let [
            OscType::String(name),
            OscType::Int(id),
            OscType::Int(action),
            OscType::Int(target),
            rest @ ..,
        ] = msg.args.as_slice()
        else {
            return Err("expected: name, id, addAction, targetID [, port, value ...]".into());
        };
        let action = AddAction::from_i32(*action).ok_or("add action must be 0-4")?;
        self.new_graph(
            name,
            *id,
            action,
            *target,
            &Self::port_overrides(rest),
            cmds,
        )
        .map(|_| ())
    }

    /// **Instantiates GraphDef `name` as group `id`** (`-1` for one of the
    /// auto range), `action` relative to `target`, its surface ports set from
    /// `ports` over the def's defaults: `/graph_new`, typed. Answers the
    /// group's id.
    pub fn new_graph(
        &mut self,
        name: &str,
        id: i32,
        action: AddAction,
        target: i32,
        ports: &[(String, f32)],
        cmds: &mut Vec<Cmd>,
    ) -> Result<i32, String> {
        if id != -1 && id <= 0 {
            return Err("group ID must be positive or -1".into());
        }
        let given = self.given_buses(name, ports)?;
        let plan = self.plan_instance(name, id, None, &given, 0)?;
        Ok(self.sort_once(cmds, |t, cmds| {
            let group_id = t.build_plan(plan, target, action, None, cmds);
            // The def's own defaults were applied as it was built; these are the
            // caller's overrides on top of them.
            for (port, value) in ports.iter().filter(|(port, _)| !given.contains_key(port)) {
                t.apply_surface(group_id, port, *value, cmds);
            }
            group_id
        }))
    }

    /// **The buses a caller gives graph `name` among its `ports`**: each one
    /// named as an external bus of the def, and as no port of it, with the
    /// first index of the run it is.
    fn given_buses(
        &self,
        name: &str,
        ports: &[(String, f32)],
    ) -> Result<HashMap<String, usize>, String> {
        let mut given = HashMap::new();
        let Some(def) = self.graph_defs.get(name) else {
            return Ok(given); // the instantiation says which def is missing
        };
        for (port, value) in ports {
            let Some(bus) = (def.buses.iter())
                .find(|bus| bus.external && bus.name == *port && !def.surface.contains_key(port))
            else {
                continue;
            };
            let count = match bus.rate {
                BusRate::Audio => self.audio_bus_count,
                BusRate::Control => self.control_bus_count,
            };
            let last = *value + bus.channels.max(1) as f32;
            if !(*value >= 0.0 && last <= count as f32) {
                return Err(format!(
                    "bus '{port}' of '{name}' is given {value}, and its {} channels are past \
                     the {count} buses there are",
                    bus.channels.max(1)
                ));
            }
            given.insert(port.clone(), *value as usize);
        }
        Ok(given)
    }

    /// **A node ended**: when it was a member marked `ends`, the group its graph
    /// ends with -- the slot around that graph when the graph is all that
    /// fills one, else the graph's own -- while that group is still there.
    pub fn member_ended(&mut self, node: i32) -> Option<i32> {
        let graph = self.graph_ends.remove(&node)?;
        let slot = self.graph_voices.iter().find_map(|(slot, voice)| {
            let mut children = voice.children.values();
            (voice.nodes.is_empty() && children.next() == Some(&graph) && children.next().is_none())
                .then_some(*slot)
        });
        let group = slot.unwrap_or(graph);
        self.mirror.get(group).is_some().then_some(group)
    }

    /// `/graph_addSlot instanceID slot id [port value ...]`: build one more of
    /// a named slot inside a running GraphDef instance, wired to its shared
    /// private buses -- a voice of a synth, a clip on a track, an effect in a
    /// chain.
    ///
    /// The slot is at the head of the instance group (the auto-sort then orders
    /// it relative to the shared mixer by its bus usage): the member itself
    /// where the slot has one, a group of them where it has more; freeing it
    /// (`/node_free`) frees its members and anything nested in them. Same atomic
    /// shape as `/graph_new`.
    /// **Adds slot `slot` to graph instance `instance`** as group `id` (`-1`
    /// for one of the auto range), its surface ports set from `ports`:
    /// `/graph_addSlot`, typed. Answers the slot's id.
    ///
    /// `def` names the def of the slot's **open** member
    /// ([`super::super::graphdef::GraphMember::open`]): required by a slot that
    /// has one, refused by one that has not.
    pub fn add_slot(
        &mut self,
        instance: i32,
        slot: &str,
        id: i32,
        def_name: Option<&str>,
        ports: &[(String, f32)],
        cmds: &mut Vec<Cmd>,
    ) -> Result<i32, String> {
        let instance = self.slot_instance(instance)?;
        let Some(inst) = self.graph_instances.get(&instance) else {
            return Err(format!("GraphDef instance {instance} not found"));
        };
        let def = Arc::clone(&inst.def);
        let external = inst.bus_index.clone();
        if !def.has_slot(slot) {
            return Err(format!("GraphDef has no '{slot}' slot"));
        }
        if id != -1 && id <= 0 {
            return Err("slot ID must be positive or -1".into());
        }
        let def = match (def.open_member(slot), def_name) {
            (None, None) => def,
            (None, Some(_)) => {
                return Err(format!(
                    "the '{slot}' slot has no open member to name a def for"
                ));
            }
            (Some(_), None) => {
                return Err(format!("the '{slot}' slot is open: name the def it holds"));
            }
            (Some(open), Some(name)) => {
                // The spec this slot is built from: the open member given its
                // def, and its kind, which is the def's own.
                let mut filled = (*def).clone();
                filled.members[open].def = name.to_string();
                if self.graph_defs.contains_key(name) {
                    filled.members[open].kind = MemberKind::Graph;
                }
                Arc::new(filled)
            }
        };
        // The slot's members are built against the instance's buses, which is
        // what "wired to the same private buses" means: every one of them is
        // external as far as this sub-graph is concerned.
        let plan = self.plan_spec(def, id, Some(slot), &external, 0)?;
        Ok(self.sort_once(cmds, |t, cmds| {
            let within = Some((instance, slot));
            let slot_id = t.build_plan(plan, instance, AddAction::Head, within, cmds);
            // The slot's own defaults were applied as it was built; these are the
            // caller's overrides on top of them.
            for (port, value) in ports {
                t.apply_surface(slot_id, port, *value, cmds);
            }
            slot_id
        }))
    }

    /// `/graph_newVoice instanceID id [port value ...]`: the voice slot's own
    /// spelling of [`CmdTranslator::add_slot`], kept because a voice is
    /// what slots were before they had names, and because MIDI notes spawn one.
    pub(in crate::osc::translate) fn graph_voice(
        &mut self,
        msg: &rosc::OscMessage,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        let [OscType::Int(instance), OscType::Int(id), rest @ ..] = msg.args.as_slice() else {
            return Err("expected: instanceID, voiceID [, port, value ...]".into());
        };
        self.add_slot(
            *instance,
            VOICE_SLOT,
            *id,
            None,
            &Self::port_overrides(rest),
            cmds,
        )
        .map(|_| ())
    }

    /// The instance an id means when a slot is added to it.
    ///
    /// A slot group that *is* one nested graph -- a track inside a multitrack, a clip
    /// inside a track -- stands for that graph, because that is what the caller
    /// was handed and what everything else about it already answers to. Any
    /// other id is itself.
    fn slot_instance(&self, id: i32) -> Result<i32, String> {
        let Some(voice) = self.graph_voices.get(&id) else {
            return Ok(id);
        };
        match voice.children.values().copied().collect::<Vec<_>>()[..] {
            [only] => Ok(only),
            [] => Err(format!(
                "{id} fills the '{}' slot with nodes, not with a graph, so it has no slots of its own",
                voice.slot
            )),
            _ => Err(format!(
                "{id} fills the '{}' slot with several graphs; name the one to add to",
                voice.slot
            )),
        }
    }

    /// `/graph_moveSlot slotID instanceID`: **a slot changes instance without
    /// being made again** -- a clip dragged to another track.
    ///
    /// A slot's wiring is baked into its members' bus controls when it is built,
    /// so moving the group alone would leave it writing the instance it came
    /// from. The move is therefore one operation: the group goes to the head of
    /// the new instance (where `/graph_addSlot` would have built it), and every
    /// bus reference in it -- its own members, and the buses handed down to the
    /// graphs nested in it and to *their* slots -- is resolved again against the
    /// new instance's buses. Nothing is freed, so whatever hangs off the nodes
    /// stays: a `/graph_map` onto one of its ports, the readers inside it, a
    /// value the hand set.
    ///
    /// The new instance must declare the slot with the same members, since the
    /// nodes are what they are; two tracks of one def always do. The slot keeps
    /// its resolved surface, its ports and its id.
    pub(in crate::osc::translate) fn graph_move_slot(
        &mut self,
        msg: &rosc::OscMessage,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        let [OscType::Int(slot_id), OscType::Int(target)] = msg.args.as_slice() else {
            return Err("expected: slotID, instanceID".into());
        };
        let slot_id = *slot_id;
        let Some(voice) = self.graph_voices.get(&slot_id) else {
            return Err(format!("{slot_id} is not a slot"));
        };
        let (from, slot) = (voice.instance, voice.slot.clone());
        let to = self.slot_instance(*target)?;
        if to == from {
            return Ok(());
        }
        let Some(old) = self.graph_instances.get(&from) else {
            return Err(format!("GraphDef instance {from} not found"));
        };
        let Some(new) = self.graph_instances.get(&to) else {
            return Err(format!("GraphDef instance {to} not found"));
        };
        let (old_def, def) = (Arc::clone(&old.def), Arc::clone(&new.def));
        let bus_index = new.bus_index.clone();
        let members = |d: &GraphDefSpec| -> Vec<serde_json::Value> {
            d.members
                .iter()
                .filter(|m| m.slot() == Some(slot.as_str()))
                .map(|m| serde_json::to_value(m).unwrap_or_default())
                .collect()
        };
        // A slot moved into something inside itself would be its own ancestor.
        let mut up = Some(to);
        while let Some(node) = up {
            if node == slot_id {
                return Err(format!(
                    "{slot_id} cannot move into {to}, which is inside it"
                ));
            }
            up = self.mirror.parent(node);
        }
        if !def.has_slot(&slot) {
            return Err(format!("instance {to} has no '{slot}' slot"));
        }
        if members(&old_def) != members(&def) {
            return Err(format!(
                "instance {to}'s '{slot}' slot is not built of the same members as {from}'s"
            ));
        }

        cmds.push(Cmd::MoveNode {
            id: slot_id,
            target: to,
            place: Place::Head,
        });
        let _ = self.mirror.move_node(slot_id, to, Place::Head);
        let voice = self.graph_voices.get_mut(&slot_id).expect("checked above");
        voice.instance = to;
        // The members are matched by position within the slot, so a def that
        // lists them at other indices still names the same nodes.
        let index_in = |d: &GraphDefSpec| -> Vec<usize> {
            d.members
                .iter()
                .enumerate()
                .filter(|(_, m)| m.slot() == Some(slot.as_str()))
                .map(|(i, _)| i)
                .collect()
        };
        let renumber: HashMap<usize, usize> =
            index_in(&old_def).into_iter().zip(index_in(&def)).collect();
        let renumbered = |map: &HashMap<usize, i32>| -> HashMap<usize, i32> {
            map.iter().map(|(i, id)| (renumber[i], *id)).collect()
        };
        voice.nodes = renumbered(&voice.nodes);
        voice.children = renumbered(&voice.children);
        let (nodes, children) = (voice.nodes.clone(), voice.children.clone());
        if let Some(inst) = self.graph_instances.get_mut(&from) {
            inst.voices.remove(&slot_id);
        }
        if let Some(inst) = self.graph_instances.get_mut(&to) {
            inst.voices.insert(slot_id);
        }

        self.rewire(&def, &nodes, &children, &bus_index, cmds);
        self.resort_from(Some(from), cmds);
        self.resort_from(Some(to), cmds);
        Ok(())
    }

    /// Resolves every bus reference of these members again against
    /// `bus_index`: the bus controls of the one-node members, their maps, and
    /// the buses handed to the nested graphs -- which re-wires those graphs'
    /// own members and slots in turn. What a build bakes, re-baked.
    fn rewire(
        &mut self,
        def: &GraphDefSpec,
        nodes: &HashMap<usize, i32>,
        children: &HashMap<usize, i32>,
        bus_index: &HashMap<String, usize>,
        cmds: &mut Vec<Cmd>,
    ) {
        for (&mi, &node) in nodes {
            let member = &def.members[mi];
            let mut touched = false;
            for (cname, cval) in &member.controls {
                let ControlValue::Bus(b) = cval else {
                    continue;
                };
                let (name, channel) = bus_channel(b);
                let Some(&first) = bus_index.get(name).filter(|_| name != "OUT") else {
                    continue;
                };
                let Some(index) = self
                    .node_defs
                    .get(&node)
                    .and_then(|d| d.control_index(cname))
                else {
                    continue;
                };
                let value = (first + channel) as f32;
                cmds.push(Cmd::SetControl {
                    id: node,
                    index,
                    value,
                });
                touched |= self.mirror.set_control(node, index, value);
            }
            for (cname, bname) in &member.maps {
                let (Some(index), Some(&bus)) = (
                    self.node_defs
                        .get(&node)
                        .and_then(|d| d.control_index(cname)),
                    bus_index.get(bname.as_str()),
                ) else {
                    continue;
                };
                cmds.push(Cmd::MapControl {
                    id: node,
                    index,
                    bus: bus as i32,
                    audio: false,
                });
                touched |= self.mirror.set_map(node, index, bus as i32, false);
            }
            if touched {
                self.reanalyze_and_resort(node, cmds);
            }
        }
        for (&mi, &child) in children {
            let mut given = HashMap::new();
            for (child_bus, value) in &def.members[mi].controls {
                if let ControlValue::Bus(b) = value {
                    let (bus, channel) = bus_channel(b);
                    if let Some(&first) = bus_index.get(bus).filter(|_| bus != "OUT") {
                        given.insert(child_bus.clone(), first + channel);
                    }
                }
            }
            let Some(inst) = self.graph_instances.get_mut(&child) else {
                continue;
            };
            // Only the buses the child was handed move; the ones it allocated
            // are its own and stay where they are.
            for (name, index) in given {
                if let Some(held) = inst.bus_index.get_mut(&name) {
                    *held = index;
                }
            }
            let child_def = Arc::clone(&inst.def);
            let child_buses = inst.bus_index.clone();
            let shared = inst.shared_nodes.clone();
            let nested = inst.children.clone();
            let slots: Vec<i32> = inst.voices.iter().copied().collect();
            self.rewire(&child_def, &shared, &nested, &child_buses, cmds);
            for id in slots {
                let Some(voice) = self.graph_voices.get(&id) else {
                    continue;
                };
                let (nodes, children) = (voice.nodes.clone(), voice.children.clone());
                self.rewire(&child_def, &nodes, &children, &child_buses, cmds);
            }
        }
    }

    /// `/graph_addSlot instanceID slot id [def] [port value ...]` off the
    /// wire. The ports come in pairs, so an odd count after `id` is a def
    /// first: the one the slot's open member holds.
    pub(in crate::osc::translate) fn graph_slot(
        &mut self,
        msg: &rosc::OscMessage,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        let [
            OscType::Int(instance),
            OscType::String(slot),
            OscType::Int(id),
            rest @ ..,
        ] = msg.args.as_slice()
        else {
            return Err("expected: instanceID, slot, id [, def] [, port, value ...]".into());
        };
        let (def, rest) = match rest {
            [OscType::String(def), ports @ ..] if rest.len() % 2 == 1 => {
                (Some(def.as_str()), ports)
            }
            _ => (None, rest),
        };
        self.add_slot(*instance, slot, *id, def, &Self::port_overrides(rest), cmds)
            .map(|_| ())
    }

    /// `/graph_map instanceID port bus [audio]`: **drive a port from a bus**
    /// instead of from a value.
    ///
    /// The other half of `/node_set` against a surface, and the one an
    /// automation needs: a curve is a node writing a control bus, and what it
    /// drives is a port -- of a track, of a clip, of an effect three levels down
    /// -- whose member ids are private and are meant to stay that way. Without
    /// this a client would have to be told the node behind a port, which is the
    /// encapsulation the surface exists to keep.
    ///
    /// A negative bus **unmaps**, which is how a curve that was switched off
    /// gives the port back to whoever sets it by hand. The port's own scaling
    /// (`mul`/`add`) is not applied: a bus carries a signal and scaling it would
    /// need a node, so a port with a scaled target maps the bus straight onto
    /// the control and the scaling belongs to whatever wrote the bus.
    pub(in crate::osc::translate) fn graph_map(
        &mut self,
        msg: &rosc::OscMessage,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        let [
            OscType::Int(instance),
            OscType::String(port),
            OscType::Int(bus),
            rest @ ..,
        ] = msg.args.as_slice()
        else {
            return Err("expected: instanceID, port, bus [, audio]".into());
        };
        let audio = matches!(rest.first(), Some(OscType::Int(1)));
        self.map_port(*instance, port, *bus, audio, cmds)
    }

    /// **Drives port `port` of graph `instance` from bus `bus`** (an audio
    /// bus when `audio`), or gives it back with a negative bus: `/graph_map`,
    /// typed.
    pub fn map_port(
        &mut self,
        instance: i32,
        port: &str,
        bus: i32,
        audio: bool,
        cmds: &mut Vec<Cmd>,
    ) -> Result<(), String> {
        let Some(targets) = self.port_targets(instance, port).cloned() else {
            return Err(format!("{instance} has no port '{port}'"));
        };
        for (node, index, _mul, _add) in targets {
            if self.map_control(node, index, bus, audio, cmds) {
                self.reanalyze_and_resort(node, cmds);
            }
        }
        Ok(())
    }

    /// **What port `port` of slot or instance `id` drives.** A slot that is one
    /// graph is both, and what the graph around it exports of it wins.
    fn port_targets(&self, id: i32, port: &str) -> Option<&Vec<(i32, u32, f32, f32)>> {
        let slot = self.graph_voices.get(&id);
        slot.and_then(|slot| slot.surface.get(port)).or_else(|| {
            self.graph_instances
                .get(&id)
                .and_then(|inst| inst.surface.get(port))
        })
    }

    /// Writes a surface-port value to its resolved member controls, scaled per
    /// target (`mul`*v + `add`), mirroring each write and re-sorting if a
    /// target turns out to be a bus-index control. `group` may be an instance
    /// (shared surface) or a voice sub-group (voice surface).
    pub(in crate::osc::translate) fn apply_surface(
        &mut self,
        group: i32,
        port: &str,
        value: f32,
        cmds: &mut Vec<Cmd>,
    ) {
        let Some(targets) = self.port_targets(group, port).cloned() else {
            return;
        };
        for (node, index, mul, add) in targets {
            if self.write_control(node, index, mul * value + add, cmds) {
                self.reanalyze_and_resort(node, cmds);
            }
        }
    }

    /// Whether `id` is a GraphDef instance or a voice sub-group -- a node whose
    /// controls are its named surface.
    pub fn is_graph(&self, id: i32) -> bool {
        self.graph_instances.contains_key(&id) || self.graph_voices.contains_key(&id)
    }

    /// **What surface port `port` of graph `id` holds**: read from the first
    /// member control it drives, that target's scaling (`mul`*v + `add`)
    /// undone -- the value the `/node_set` that set it wrote. `None` for a
    /// port the graph does not have or a member that holds no value.
    pub fn graph_port_value(&self, id: i32, port: &str) -> Option<f32> {
        let &(node, index, mul, add) = self.port_targets(id, port)?.first()?;
        let (_, controls) = self.mirror.synth_info(node)?;
        let value = *controls.get(index as usize)?;
        Some(if mul == 0.0 { add } else { (value - add) / mul })
    }

    /// Drops the translator-side state of a freed GraphDef node: a slot
    /// sub-group (forget it, detach from its instance) or an instance group
    /// (reclaim its private buses and forget its slots). A no-op for ordinary
    /// nodes. The actual node teardown is the `/node_free` `FreeNode` itself.
    ///
    /// **Recursive, because instancing is.** A nested graph is a registered
    /// instance of its own with buses of its own, and freeing the group it sits
    /// in frees the nodes but not the bookkeeping -- so the children are walked
    /// here. External buses are never released: they were the parent's, and the
    /// child only ever borrowed the index.
    pub(in crate::osc::translate) fn free_graph_node(&mut self, id: i32) {
        if let Some(voice) = self.graph_voices.remove(&id) {
            if let Some(inst) = self.graph_instances.get_mut(&voice.instance) {
                inst.voices.remove(&id);
            }
            for (_, child) in voice.children {
                self.free_graph_node(child);
            }
            return;
        }
        if let Some(inst) = self.graph_instances.remove(&id) {
            for v in inst.voices {
                self.free_graph_node(v);
            }
            for (_, child) in inst.children {
                self.free_graph_node(child);
            }
            // A refused release here would mean the instance lost track of a
            // bus -- surface it, never absorb it.
            for (first, width) in inst.audio_buses {
                if self.graph_audio_buses.release(first as i64, width).is_err() {
                    tracing::warn!("graph instance {id} released untracked audio bus {first}");
                }
            }
            for (first, width) in inst.control_buses {
                if self
                    .graph_control_buses
                    .release(first as i64, width)
                    .is_err()
                {
                    tracing::warn!("graph instance {id} released untracked control bus {first}");
                }
            }
        }
    }
}
