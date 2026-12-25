use std::mem;

use rustc_data_structures::fx::{FxHashMap, FxIndexMap};
use rustc_index::IndexVec;
use rustc_index::bit_set::DenseBitSet;
use rustc_middle::bug;
use rustc_middle::mir::measurement::{Region, Site, id, instance_id, region_id, site_id};
use rustc_middle::mir::{
    self, BasicBlock, CallSite, MeasurementRegionKind, OUTERMOST_SOURCE_SCOPE, SourceScope,
    StatementKind, UnwindTerminateReason,
};
use rustc_middle::ty::layout::HasTyCtxt;
use rustc_middle::ty::{self, Instance};

use super::FunctionCx;
use crate::traits::*;

/// How a source loop repeats in the emitted function.
#[derive(Clone, Copy)]
enum Header {
    /// The block heads a MIR loop, so a physical loop repeats the source loop.
    Physical(BasicBlock),
    /// No backedge reaches the loop's header: its body runs at most once.
    Once,
}

struct Loop<N> {
    origin: SourceScope,
    header: Option<Header>,
    ordinal: Option<(u128, N)>,
}

/// The measurement origins of one function: its source loops and the origins built so far.
pub(super) struct Origins<N> {
    loops: FxIndexMap<SourceScope, Loop<N>>,
    cache: FxHashMap<(SourceScope, Option<CallSite>), (N, Option<N>)>,
}

impl<N> Default for Origins<N> {
    fn default() -> Self {
        Origins { loops: FxIndexMap::default(), cache: FxHashMap::default() }
    }
}

impl<N> Origins<N> {
    /// `successors` are the edges codegen follows between the `reachable` blocks.
    pub(super) fn new(
        mir: &mir::Body<'_>,
        reachable: &DenseBitSet<BasicBlock>,
        successors: &IndexVec<BasicBlock, Vec<BasicBlock>>,
    ) -> Self {
        let mut loops: FxIndexMap<_, _> = mir
            .measurement_regions
            .iter()
            .filter_map(|region| match region.kind {
                MeasurementRegionKind::Loop { origin, .. } => {
                    Some((region.scope, Loop { origin, header: None, ordinal: None }))
                }
                MeasurementRegionKind::Function { .. } => None,
            })
            .collect();
        let mut predecessors = IndexVec::from_elem(Vec::new(), &mir.basic_blocks);
        for bb in reachable.iter() {
            for &succ in &successors[bb] {
                predecessors[succ].push(bb);
            }
        }
        let repeats = |header: BasicBlock| {
            if header == mir::START_BLOCK {
                return !predecessors[header].is_empty();
            }
            let mut avoiding = DenseBitSet::new_empty(mir.basic_blocks.len());
            let mut to_visit = vec![mir::START_BLOCK];
            while let Some(bb) = to_visit.pop() {
                if bb != header && avoiding.insert(bb) {
                    to_visit.extend(successors[bb].iter().copied());
                }
            }
            predecessors[header].iter().any(|&pred| !avoiding.contains(pred))
        };
        for bb in reachable.iter() {
            let mut first = true;
            for statement in &mir.basic_blocks[bb].statements {
                if !matches!(statement.kind, StatementKind::LoopHeader) {
                    continue;
                }
                let header = if first && repeats(bb) { Header::Physical(bb) } else { Header::Once };
                first = false;
                let scope = statement.source_info.scope;
                let Some(lp) = loops.get_mut(&scope) else {
                    bug!("loop header marker in {bb:?} outside a loop scope ({scope:?})")
                };
                if lp.header.replace(header).is_some() {
                    bug!("two loop header markers for the loop scope {scope:?}");
                }
            }
        }
        Origins { loops, cache: FxHashMap::default() }
    }
}

/// The part of a scope chain that belongs to one instance, outermost loops first.
struct Segment<'tcx> {
    instance: Instance<'tcx>,
    entry: Option<CallSite>,
    loops: Vec<SourceScope>,
}

impl<'a, 'tcx, Bx: BuilderMethods<'a, 'tcx>> FunctionCx<'a, 'tcx, Bx> {
    /// Gives every instruction `bx` inserts from now on the origin of `scope`, and every call
    /// it inserts the call site `site`.
    pub(super) fn set_measurement_origin(
        &mut self,
        bx: &mut Bx,
        scope: SourceScope,
        site: Option<CallSite>,
    ) {
        let (records, call_sites) = self.measurement_origin(scope, site);
        bx.set_measurement_origin(records, call_sites);
    }

    /// The origin of the function's entry: its own record and no loops.
    pub(super) fn entry_measurement_origin(&mut self) -> Bx::MeasurementNode {
        self.measurement_origin(OUTERMOST_SOURCE_SCOPE, None).0
    }

    /// The origin of a call codegen adds to reach the panic handler of `reason`.
    pub(super) fn set_terminate_measurement_origin(
        &mut self,
        bx: &mut Bx,
        reason: UnwindTerminateReason,
    ) {
        let records = self.entry_measurement_origin();
        let tcx = self.cx.tcx();
        let frame = MeasurementFrame {
            instance: id(instance_id(tcx, self.instance)),
            site: id(site_id(tcx, self.instance, Site::Terminate(reason))),
        };
        let call_sites = self.cx.measurement_call_site(&[frame], &[]);
        bx.set_measurement_origin(records, Some(call_sites));
    }

    /// Binds every source loop an emitted instruction indexes by ordinal to its physical loop.
    pub(super) fn bind_measurement_loops(&mut self) {
        let bound: Vec<_> = self
            .origins
            .loops
            .values()
            .filter_map(|lp| match (lp.header, lp.ordinal) {
                (Some(Header::Physical(bb)), Some((region, ordinal))) => Some((bb, region, ordinal)),
                _ => None,
            })
            .collect();
        if bound.is_empty() {
            return;
        }
        let loops: Vec<_> =
            bound.into_iter().map(|(bb, region, ordinal)| (self.llbb(bb), region, ordinal)).collect();
        self.cx.bind_measurement_loops(self.llfn, &loops);
    }

    fn measurement_origin(
        &mut self,
        scope: SourceScope,
        site: Option<CallSite>,
    ) -> (Bx::MeasurementNode, Option<Bx::MeasurementNode>) {
        if let Some(&origin) = self.origins.cache.get(&(scope, site)) {
            return origin;
        }
        let tcx = self.cx.tcx();
        let segments = self.measurement_segments(scope);
        let instances: Vec<u128> =
            segments.iter().map(|segment| id(instance_id(tcx, segment.instance))).collect();
        let frames: Vec<MeasurementFrame> = segments
            .windows(2)
            .zip(&instances)
            .map(|(pair, &caller)| {
                let entry = pair[1].entry.unwrap_or_else(|| bug!("an inlined scope without its call"));
                MeasurementFrame { instance: caller, site: id(site_id(tcx, pair[0].instance, Site::Mir(entry))) }
            })
            .collect();
        let mut axes = Vec::new();
        let mut ends = Vec::with_capacity(segments.len());
        for segment in &segments {
            for &lp in &segment.loops {
                axes.push(self.measurement_axis(segment.instance, lp));
            }
            ends.push(axes.len());
        }
        let mut records = Vec::new();
        for (k, segment) in segments.iter().enumerate() {
            let (context, point) = (&frames[..k], &axes[..ends[k]]);
            let function = id(region_id(tcx, segment.instance, Region::Function));
            records.push(MeasurementRecord { instance: instances[k], region: function, context, point });
            for &lp in &segment.loops {
                let region = id(region_id(tcx, segment.instance, Region::Loop(self.origins.loops[&lp].origin)));
                records.push(MeasurementRecord { instance: instances[k], region, context, point });
            }
        }
        let records = self.cx.measurement_records(&records);
        let call_sites = site.map(|site| {
            let last = segments.last().unwrap();
            let mut context = frames.clone();
            context.push(MeasurementFrame {
                instance: *instances.last().unwrap(),
                site: id(site_id(tcx, last.instance, Site::Mir(site))),
            });
            self.cx.measurement_call_site(&context, &axes)
        });
        self.origins.cache.insert((scope, site), (records, call_sites));
        (records, call_sites)
    }

    fn measurement_axis(
        &mut self,
        instance: Instance<'tcx>,
        scope: SourceScope,
    ) -> MeasurementAxis<Bx::MeasurementNode> {
        let tcx = self.cx.tcx();
        let cx = self.cx;
        let lp = self.origins.loops.get_mut(&scope).unwrap();
        let region = id(region_id(tcx, instance, Region::Loop(lp.origin)));
        let index = match lp.header {
            Some(Header::Physical(_)) => {
                let (_, ordinal) = *lp.ordinal.get_or_insert_with(|| (region, cx.measurement_ordinal()));
                MeasurementIndex::Ordinal(ordinal)
            }
            Some(Header::Once) => MeasurementIndex::Natural(0),
            None => bug!("the loop scope {scope:?} has no header in {:?}", self.instance),
        };
        MeasurementAxis { region, index }
    }

    fn measurement_segments(&self, scope: SourceScope) -> Vec<Segment<'tcx>> {
        let tcx = self.cx.tcx();
        let mut segments = Vec::new();
        let mut loops = Vec::new();
        let mut current = Some(scope);
        while let Some(scope) = current {
            let data = &self.mir.source_scopes[scope];
            if self.origins.loops.contains_key(&scope) {
                loops.push(scope);
            }
            if let Some((callee, _, site)) = data.inlined {
                loops.reverse();
                let instance = self.instance.instantiate_mir_and_normalize_erasing_regions(
                    tcx,
                    ty::TypingEnv::fully_monomorphized(),
                    ty::EarlyBinder::bind(tcx, callee),
                );
                segments.push(Segment { instance, entry: Some(site), loops: mem::take(&mut loops) });
            }
            current = data.parent_scope;
        }
        loops.reverse();
        segments.push(Segment { instance: self.instance, entry: None, loops });
        segments.reverse();
        segments
    }
}
