use rustc_abi::{BackendRepr, Primitive, Reg, RegKind, Size};
use rustc_data_structures::fingerprint::Fingerprint;
use rustc_data_structures::fx::{FxHashSet, FxIndexMap, FxIndexSet};
use rustc_errors::{Diag, E0807, struct_span_code_err};
use rustc_hir::attrs::MeasurementProviderKind;
use rustc_hir::attrs::lang_items::LangItem;
use rustc_hir::def_id::DefId;
use rustc_hir::find_attr;
use rustc_middle::bug;
use rustc_middle::middle::measurement::{LoopRegion, is_workspace_crate};
use rustc_middle::mir::measurement::{instance_id, region_id};
use rustc_middle::mir::interpret::{AllocId, GlobalAlloc, Scalar};
use rustc_middle::mir::measurement::Region;
use rustc_middle::mir::visit::Visitor as MirVisitor;
use rustc_middle::mir::{self, Location, MeasurementRegionKind};
use rustc_middle::mono::MonoItem;
use rustc_middle::ty::adjustment::PointerCoercion;
use rustc_middle::ty::layout::ValidityRequirement;
use rustc_middle::ty::print::with_no_trimmed_paths;
use rustc_middle::ty::{self, Instance, InstanceKind, ShimKind, Ty, TyCtxt, TypeFoldable};
use rustc_session::config::CrateType;
use rustc_span::{Span, Spanned};
use rustc_target::callconv::{ArgAbi, FnAbi, PassMode};

use crate::collector::{
    MonoItemCollectionStrategy, assert_panic_lang_item, collect_roots, find_tails_for_unsizing,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ScalarKey {
    Int(Size),
    Float(Size),
    Pointer,
}

impl ScalarKey {
    fn of(primitive: Primitive) -> Self {
        match primitive {
            Primitive::Int(integer, _) => Self::Int(integer.size()),
            Primitive::Float(float) => Self::Float(float.size()),
            Primitive::Pointer(_) => Self::Pointer,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RegKey {
    Integer(Size),
    Float(Size),
    Vector(Size),
}

impl RegKey {
    fn of(reg: &Reg) -> Self {
        match reg.kind {
            RegKind::Integer => Self::Integer(reg.size),
            RegKind::Float => Self::Float(reg.size),
            RegKind::Vector { .. } => Self::Vector(reg.size),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum PassKey {
    Scalar(ScalarKey),
    Vector(ScalarKey, Size),
    Aggregate(Size),
    Pair(ScalarKey, ScalarKey),
    Cast {
        pad_i32: bool,
        prefix: Vec<RegKey>,
        rest_offset: Option<Size>,
        rest: RegKey,
        total: Size,
    },
    Indirect {
        meta: bool,
    },
}

impl PassKey {
    fn of<'tcx>(arg: &ArgAbi<'tcx, Ty<'tcx>>) -> Option<Self> {
        let layout = arg.layout;
        Some(match &arg.mode {
            PassMode::Ignore => return None,
            PassMode::Direct(_) => match layout.backend_repr {
                BackendRepr::Scalar(scalar) => Self::Scalar(ScalarKey::of(scalar.primitive())),
                BackendRepr::SimdVector { element, .. } => {
                    Self::Vector(ScalarKey::of(element.primitive()), layout.size)
                }
                _ => Self::Aggregate(layout.size),
            },
            PassMode::Pair(..) => match layout.backend_repr {
                BackendRepr::ScalarPair { a, b, .. } => {
                    Self::Pair(ScalarKey::of(a.primitive()), ScalarKey::of(b.primitive()))
                }
                repr => bug!("value passed as a pair has {repr:?}"),
            },
            PassMode::Cast { pad_i32, cast } => Self::Cast {
                pad_i32: *pad_i32,
                prefix: cast.prefix.iter().map(RegKey::of).collect(),
                rest_offset: cast.rest_offset,
                rest: RegKey::of(&cast.rest.unit),
                total: cast.rest.total,
            },
            PassMode::Indirect { meta_attrs, .. } => Self::Indirect { meta: meta_attrs.is_some() },
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct AbiKey {
    args: Vec<PassKey>,
    ret: Option<PassKey>,
    c_variadic: bool,
}

impl AbiKey {
    fn of<'tcx>(abi: &FnAbi<'tcx, Ty<'tcx>>) -> Self {
        Self {
            args: abi.args.iter().filter_map(PassKey::of).collect(),
            ret: PassKey::of(&abi.ret),
            c_variadic: abi.c_variadic,
        }
    }

    fn of_instance<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>) -> Option<Self> {
        let input =
            ty::TypingEnv::fully_monomorphized().as_query_input((instance, ty::List::empty()));
        tcx.fn_abi_of_instance(input).ok().map(|abi| Self::of(abi))
    }

    fn of_fn_ptr<'tcx>(tcx: TyCtxt<'tcx>, fn_ptr: Ty<'tcx>) -> Option<Self> {
        let input = ty::TypingEnv::fully_monomorphized()
            .as_query_input((fn_ptr.fn_sig(tcx), ty::List::empty()));
        tcx.fn_abi_of_fn_ptr(input).ok().map(|abi| Self::of(abi))
    }
}

#[derive(Clone, Debug)]
enum Call<'tcx> {
    Direct(Instance<'tcx>),
    Indirect(Option<AbiKey>),
    External(Option<Instance<'tcx>>),
}

struct Site<'tcx> {
    call: Call<'tcx>,
    span: Span,
}

struct Taken {
    key: Option<AbiKey>,
    span: Span,
}

#[derive(Default)]
struct Program<'tcx> {
    calls: FxIndexMap<Instance<'tcx>, Vec<Site<'tcx>>>,
    taken: FxIndexMap<Instance<'tcx>, Taken>,
    queued: FxHashSet<Instance<'tcx>>,
    queue: Vec<Instance<'tcx>>,
    statics: FxHashSet<DefId>,
    allocs: FxHashSet<AllocId>,
}

fn has_body<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>) -> bool {
    match instance.def {
        InstanceKind::Item(def_id) => tcx.is_mir_available(def_id),
        InstanceKind::Intrinsic(_) | InstanceKind::LlvmIntrinsic(_) | InstanceKind::Virtual(..) => {
            false
        }
        InstanceKind::Shim(_) => true,
    }
}

impl<'tcx> Program<'tcx> {
    fn collect(tcx: TyCtxt<'tcx>, strategy: MonoItemCollectionStrategy) -> Self {
        let mut program = Self::default();
        for root in collect_roots(tcx, strategy) {
            match root {
                MonoItem::Fn(instance) => program.enqueue(tcx, instance),
                MonoItem::Static(def_id) => program.visit_static(tcx, def_id),
                MonoItem::GlobalAsm(_) => {}
            }
        }
        while let Some(instance) = program.queue.pop() {
            let body = tcx.instance_mir(instance.def);
            let mut scan = Scan { tcx, instance, body, program: &mut program, sites: Vec::new() };
            scan.visit_body(body);
            let sites = scan.sites;
            program.calls.insert(instance, sites);
        }
        program
    }

    fn enqueue(&mut self, tcx: TyCtxt<'tcx>, instance: Instance<'tcx>) {
        if has_body(tcx, instance) && self.queued.insert(instance) {
            self.queue.push(instance);
        }
    }

    fn take(&mut self, tcx: TyCtxt<'tcx>, instance: Instance<'tcx>, span: Span) {
        if !self.taken.contains_key(&instance) {
            self.taken.insert(instance, Taken { key: AbiKey::of_instance(tcx, instance), span });
            self.enqueue(tcx, instance);
        }
    }

    fn visit_static(&mut self, tcx: TyCtxt<'tcx>, def_id: DefId) {
        if !self.statics.insert(def_id) || tcx.is_foreign_item(def_id) {
            return;
        }
        if let Ok(alloc) = tcx.eval_static_initializer(def_id) {
            let span = tcx.def_span(def_id);
            for prov in alloc.inner().provenance().ptrs().values() {
                self.visit_alloc(tcx, prov.alloc_id(), span);
            }
        }
    }

    fn visit_alloc(&mut self, tcx: TyCtxt<'tcx>, alloc_id: AllocId, span: Span) {
        if !self.allocs.insert(alloc_id) {
            return;
        }
        match tcx.global_alloc(alloc_id) {
            GlobalAlloc::Static(def_id) => self.visit_static(tcx, def_id),
            GlobalAlloc::Memory(alloc) => {
                for prov in alloc.inner().provenance().ptrs().values() {
                    self.visit_alloc(tcx, prov.alloc_id(), span);
                }
            }
            GlobalAlloc::Function { instance, .. } => self.take(tcx, instance, span),
            GlobalAlloc::VTable(ty, dyn_ty) => {
                let principal = dyn_ty
                    .principal()
                    .map(|principal| tcx.instantiate_bound_regions_with_erased(principal));
                self.visit_alloc(tcx, tcx.vtable_allocation((ty, principal)), span);
            }
            GlobalAlloc::TypeId { .. } => {}
        }
    }

    fn visit_const_value(&mut self, tcx: TyCtxt<'tcx>, value: mir::ConstValue, span: Span) {
        match value {
            mir::ConstValue::Scalar(Scalar::Ptr(ptr, _)) => {
                self.visit_alloc(tcx, ptr.provenance.alloc_id(), span)
            }
            mir::ConstValue::Indirect { alloc_id, .. }
            | mir::ConstValue::Slice { alloc_id, .. } => self.visit_alloc(tcx, alloc_id, span),
            _ => {}
        }
    }
}

struct Scan<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    body: &'tcx mir::Body<'tcx>,
    program: &'a mut Program<'tcx>,
    sites: Vec<Site<'tcx>>,
}

impl<'a, 'tcx> Scan<'a, 'tcx> {
    fn mono<T: TypeFoldable<TyCtxt<'tcx>>>(&self, value: T) -> T {
        self.instance.instantiate_mir_and_normalize_erasing_regions(
            self.tcx,
            ty::TypingEnv::fully_monomorphized(),
            ty::EarlyBinder::bind(self.tcx, value),
        )
    }

    fn resolve(&self, def_id: DefId, args: ty::GenericArgsRef<'tcx>, span: Span) -> Instance<'tcx> {
        Instance::expect_resolve(self.tcx, ty::TypingEnv::fully_monomorphized(), def_id, args, span)
    }

    fn call(&mut self, callee: Instance<'tcx>, span: Span) {
        let call = match callee.def {
            InstanceKind::Virtual(..) => Call::Indirect(AbiKey::of_instance(self.tcx, callee)),
            InstanceKind::Intrinsic(_)
            | InstanceKind::LlvmIntrinsic(_)
            | InstanceKind::Shim(ShimKind::DropGlue(_, None)) => return,
            _ if has_body(self.tcx, callee) => {
                self.program.enqueue(self.tcx, callee);
                Call::Direct(callee)
            }
            _ => Call::External(Some(callee)),
        };
        self.sites.push(Site { call, span });
    }

    fn call_lang_item(&mut self, item: LangItem, span: Span) {
        let callee = Instance::mono(self.tcx, self.tcx.require_lang_item(item, span));
        self.call(callee, span);
    }

    fn take_fn(&mut self, fn_ty: Ty<'tcx>, span: Span) {
        if let ty::FnDef(def_id, args) = *fn_ty.kind() {
            let env = ty::TypingEnv::fully_monomorphized();
            let Some(instance) = Instance::resolve_for_fn_ptr(self.tcx, env, def_id, args) else {
                bug!("failed to resolve instance for {fn_ty}")
            };
            self.program.take(self.tcx, instance, span);
        }
    }

    fn intrinsic(
        &mut self,
        callee: Instance<'tcx>,
        args: &[Spanned<mir::Operand<'tcx>>],
        span: Span,
    ) {
        let tcx = self.tcx;
        if let Some(intrinsic) = tcx.intrinsic(callee.def_id()) {
            if ValidityRequirement::from_intrinsic(intrinsic.name).is_some() {
                self.call_lang_item(LangItem::PanicNounwind, span);
            } else if !intrinsic.must_be_overridden {
                self.call(Instance::new_raw(callee.def_id(), callee.args), span);
            }
        }
        for arg in args {
            let ty = self.mono(arg.node.ty(self.body, tcx));
            match *ty.kind() {
                ty::FnPtr(..) => {
                    self.sites.push(Site { call: Call::Indirect(AbiKey::of_fn_ptr(tcx, ty)), span })
                }
                ty::FnDef(def_id, args) => {
                    let instance = self.resolve(def_id, args, span);
                    self.call(instance, span);
                }
                _ => {}
            }
        }
    }
}

impl<'a, 'tcx> MirVisitor<'tcx> for Scan<'a, 'tcx> {
    fn visit_rvalue(&mut self, rvalue: &mir::Rvalue<'tcx>, location: Location) {
        let tcx = self.tcx;
        let span = self.body.source_info(location).span;
        match *rvalue {
            mir::Rvalue::Cast(
                mir::CastKind::PointerCoercion(PointerCoercion::Unsize, _),
                ref operand,
                target_ty,
            ) => {
                let source_ty = self.mono(operand.ty(self.body, tcx));
                let target_ty = self.mono(target_ty);
                let (source_ty, target_ty) =
                    find_tails_for_unsizing(tcx.at(span), source_ty, target_ty);
                if let ty::Dynamic(dyn_ty, ..) = *target_ty.kind()
                    && !source_ty.is_trait()
                {
                    let principal = dyn_ty
                        .principal()
                        .map(|principal| tcx.instantiate_bound_regions_with_erased(principal));
                    self.program.visit_alloc(
                        tcx,
                        tcx.vtable_allocation((source_ty, principal)),
                        span,
                    );
                }
            }
            mir::Rvalue::Cast(
                mir::CastKind::PointerCoercion(PointerCoercion::ReifyFnPointer(_), _),
                ref operand,
                _,
            ) => {
                let fn_ty = self.mono(operand.ty(self.body, tcx));
                self.take_fn(fn_ty, span);
            }
            mir::Rvalue::Cast(
                mir::CastKind::PointerCoercion(PointerCoercion::ClosureFnPointer(_), _),
                ref operand,
                _,
            ) => {
                let source_ty = self.mono(operand.ty(self.body, tcx));
                let ty::Closure(def_id, args) = *source_ty.kind() else {
                    bug!("closure-to-fn-pointer cast of {source_ty}")
                };
                let instance =
                    Instance::resolve_closure(tcx, def_id, args, ty::ClosureKind::FnOnce);
                self.program.take(tcx, instance, span);
            }
            mir::Rvalue::ThreadLocalRef(def_id) => self.program.visit_static(tcx, def_id),
            _ => {}
        }
        self.super_rvalue(rvalue, location);
    }

    fn visit_const_operand(&mut self, constant: &mir::ConstOperand<'tcx>, _location: Location) {
        let const_ = self.mono(constant.const_);
        if let Ok(value) =
            const_.eval(self.tcx, ty::TypingEnv::fully_monomorphized(), constant.span)
        {
            self.program.visit_const_value(self.tcx, value, constant.span);
        }
    }

    fn visit_terminator(&mut self, terminator: &mir::Terminator<'tcx>, location: Location) {
        let tcx = self.tcx;
        let span = self.body.source_info(location).span;
        match terminator.kind {
            mir::TerminatorKind::Call { ref func, ref args, .. }
            | mir::TerminatorKind::TailCall { ref func, ref args, .. } => {
                let callee_ty = self.mono(func.ty(self.body, tcx));
                match *callee_ty.kind() {
                    ty::FnDef(def_id, fn_args) => {
                        let callee = self.resolve(def_id, fn_args, span);
                        if let InstanceKind::Intrinsic(_) = callee.def {
                            self.intrinsic(callee, args, span);
                        } else {
                            self.call(callee, span);
                        }
                    }
                    ty::FnPtr(..) => self.sites.push(Site {
                        call: Call::Indirect(AbiKey::of_fn_ptr(tcx, callee_ty)),
                        span,
                    }),
                    _ => bug!("call of {callee_ty}"),
                }
            }
            mir::TerminatorKind::Drop { ref place, .. } => {
                let ty = self.mono(place.ty(self.body, tcx).ty);
                let glue = Instance::resolve_drop_glue(tcx, ty);
                if let ty::Dynamic(..) = ty.kind() {
                    let virtual_drop =
                        Instance { def: InstanceKind::Virtual(glue.def_id(), 0), args: glue.args };
                    self.sites.push(Site {
                        call: Call::Indirect(AbiKey::of_instance(tcx, virtual_drop)),
                        span,
                    });
                } else {
                    self.call(glue, span);
                }
            }
            mir::TerminatorKind::InlineAsm { ref operands, .. } => {
                for operand in operands {
                    match *operand {
                        mir::InlineAsmOperand::SymFn { ref value } => {
                            let fn_ty = self.mono(value.const_.ty());
                            self.take_fn(fn_ty, span);
                        }
                        mir::InlineAsmOperand::SymStatic { def_id } => {
                            self.program.visit_static(tcx, def_id)
                        }
                        _ => {}
                    }
                }
                self.sites.push(Site { call: Call::External(None), span });
            }
            mir::TerminatorKind::Assert { ref msg, .. } => {
                self.call_lang_item(assert_panic_lang_item(msg), span)
            }
            mir::TerminatorKind::UnwindTerminate(reason) => {
                self.call_lang_item(reason.lang_item(), span)
            }
            _ => {}
        }
        if let Some(mir::UnwindAction::Terminate(reason)) = terminator.unwind() {
            self.call_lang_item(reason.lang_item(), span);
        }
        self.super_terminator(terminator, location);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Node<'tcx> {
    Instance(Instance<'tcx>),
    External,
}

#[derive(Clone)]
enum Hop<'tcx> {
    Direct,
    Indirect,
    External(Option<Instance<'tcx>>),
    AddressTaken,
}

struct Edge<'tcx> {
    from: Node<'tcx>,
    hop: Hop<'tcx>,
    span: Span,
}

struct Reach<'tcx> {
    parents: FxIndexMap<Node<'tcx>, Option<Edge<'tcx>>>,
}

impl<'tcx> Reach<'tcx> {
    fn walk(tcx: TyCtxt<'tcx>, program: &Program<'tcx>, roots: &[(Instance<'tcx>, Span)]) -> Self {
        let mut by_key: FxIndexMap<&Option<AbiKey>, Vec<Instance<'tcx>>> = FxIndexMap::default();
        for (&instance, taken) in &program.taken {
            by_key.entry(&taken.key).or_default().push(instance);
        }
        let target = |instance: Instance<'tcx>| {
            if has_body(tcx, instance) { Node::Instance(instance) } else { Node::External }
        };
        let mut parents = FxIndexMap::default();
        for &(root, _) in roots {
            parents.entry(Node::Instance(root)).or_insert(None);
        }
        let mut next = 0;
        while let Some((&node, _)) = parents.get_index(next) {
            next += 1;
            let mut edges: Vec<(Node<'tcx>, Edge<'tcx>)> = Vec::new();
            match node {
                Node::Instance(instance) => {
                    for site in program.calls.get(&instance).into_iter().flatten() {
                        let edge = |hop| Edge { from: node, hop, span: site.span };
                        match &site.call {
                            Call::Direct(callee) => {
                                edges.push((Node::Instance(*callee), edge(Hop::Direct)))
                            }
                            Call::Indirect(key) => {
                                let callees: Vec<Instance<'tcx>> = match key {
                                    Some(_) => by_key
                                        .get(key)
                                        .into_iter()
                                        .chain(by_key.get(&None))
                                        .flatten()
                                        .copied()
                                        .collect(),
                                    None => program.taken.keys().copied().collect(),
                                };
                                for callee in callees {
                                    edges.push((target(callee), edge(Hop::Indirect)));
                                }
                            }
                            Call::External(callee) => {
                                edges.push((Node::External, edge(Hop::External(*callee))))
                            }
                        }
                    }
                }
                Node::External => {
                    for (&instance, taken) in &program.taken {
                        if has_body(tcx, instance) {
                            let edge =
                                Edge { from: node, hop: Hop::AddressTaken, span: taken.span };
                            edges.push((Node::Instance(instance), edge));
                        }
                    }
                }
            }
            for (to, edge) in edges {
                parents.entry(to).or_insert(Some(edge));
            }
        }
        Self { parents }
    }

    fn path(&self, mut node: Node<'tcx>) -> (Instance<'tcx>, Vec<(Node<'tcx>, &Edge<'tcx>)>) {
        let mut hops = Vec::new();
        loop {
            match &self.parents[&node] {
                Some(edge) => {
                    hops.push((node, edge));
                    node = edge.from;
                }
                None => {
                    let Node::Instance(root) = node else {
                        bug!("the external node is never a root")
                    };
                    hops.reverse();
                    return (root, hops);
                }
            }
        }
    }
}

fn path_str(tcx: TyCtxt<'_>, def_id: DefId) -> String {
    with_no_trimmed_paths!(tcx.def_path_str(def_id))
}

fn note_hop<'tcx>(tcx: TyCtxt<'tcx>, diag: &mut Diag<'_>, to: Node<'tcx>, edge: &Edge<'tcx>) {
    let name = |node: Node<'tcx>| match node {
        Node::Instance(instance) => path_str(tcx, instance.def_id()),
        Node::External => bug!("the external node has no name"),
    };
    let message = match (&edge.hop, to) {
        (Hop::Direct, _) => format!("`{}` calls `{}`", name(edge.from), name(to)),
        (Hop::Indirect, Node::Instance(_)) => format!(
            "`{}` may call `{}` through a function pointer or `dyn` call of the same signature",
            name(edge.from),
            name(to),
        ),
        (Hop::Indirect, Node::External) => format!(
            "`{}` may call code outside the program through a function pointer or `dyn` call",
            name(edge.from),
        ),
        (Hop::External(Some(callee)), _) => format!(
            "`{}` calls `{}`, which has no MIR, so it may call any function whose address is taken",
            name(edge.from),
            path_str(tcx, callee.def_id()),
        ),
        (Hop::External(None), _) => format!(
            "inline assembly in `{}` may call any function whose address is taken",
            name(edge.from),
        ),
        (Hop::AddressTaken, _) => format!("the address of `{}` is taken here", name(to)),
    };
    diag.span_note(edge.span, message);
}

fn roots_by_provider<'tcx>(
    tcx: TyCtxt<'tcx>,
    program: &Program<'tcx>,
) -> FxIndexMap<Ty<'tcx>, Vec<(Instance<'tcx>, Span)>> {
    let mut roots: FxIndexMap<Ty<'tcx>, Vec<_>> = FxIndexMap::default();
    for &instance in program.calls.keys() {
        let Ok(declarations) = tcx.measurement_declarations(instance) else { continue };
        for declaration in declarations {
            let block_cost = match declaration.key.provider.kind() {
                ty::Adt(adt, _) => {
                    find_attr!(tcx, adt.did(), Measurement(MeasurementProviderKind::BlockCost))
                }
                _ => false,
            };
            if block_cost
                && declaration.key.target == instance
                && declaration.region == Region::Function
            {
                roots
                    .entry(declaration.key.provider)
                    .or_default()
                    .push((instance, declaration.span));
            }
        }
    }
    roots
}

pub(crate) fn measurement_loop_regions<'tcx>(
    tcx: TyCtxt<'tcx>,
    (): (),
) -> &'tcx [LoopRegion] {
    let links =
        tcx.crate_types().iter().any(|ty| !matches!(ty, CrateType::Rlib | CrateType::ProcMacro));
    if !links {
        return &[];
    }
    let strategy = if tcx.sess.link_dead_code() {
        MonoItemCollectionStrategy::Eager
    } else {
        MonoItemCollectionStrategy::Lazy
    };
    let id = |fingerprint: Fingerprint| u128::from_le_bytes(fingerprint.to_le_bytes());
    let program = Program::collect(tcx, strategy);
    let mut regions = FxIndexSet::default();
    for (provider, roots) in roots_by_provider(tcx, &program) {
        let ty::Adt(adt, _) = provider.kind() else { continue };
        let reach = Reach::walk(tcx, &program, &roots);
        for &node in reach.parents.keys() {
            let Node::Instance(instance) = node else { continue };
            let Ok(declarations) = tcx.measurement_declarations(instance) else { continue };
            for declaration in declarations {
                let Some((name, _)) = declaration.key.region else { continue };
                if declaration.key.provider != provider {
                    continue;
                }
                let target = declaration.key.target;
                regions.insert(LoopRegion {
                    provider: adt.did(),
                    name,
                    instance: id(instance_id(tcx, target)),
                    region: id(region_id(tcx, target, declaration.region)),
                });
            }
        }
    }
    tcx.arena.alloc_from_iter(regions)
}

pub(crate) fn check_unmarked_loops(tcx: TyCtxt<'_>, strategy: MonoItemCollectionStrategy) {
    let links =
        tcx.crate_types().iter().any(|ty| !matches!(ty, CrateType::Rlib | CrateType::ProcMacro));
    if !links || tcx.sess.opts.unstable_opts.measurement_workspace.is_empty() {
        return;
    }
    let program = Program::collect(tcx, strategy);
    let mut reported = FxHashSet::default();
    for (provider, roots) in roots_by_provider(tcx, &program) {
        let reach = Reach::walk(tcx, &program, &roots);
        for &node in reach.parents.keys() {
            let Node::Instance(instance) = node else { continue };
            let body = tcx.instance_mir(instance.def);
            for marker in &body.measurement_regions {
                let MeasurementRegionKind::Loop { providers, .. } = &marker.kind else { continue };
                let scope = &body.source_scopes[marker.scope];
                let inlined = if scope.inlined.is_some() {
                    Some(marker.scope)
                } else {
                    scope.inlined_parent_scope
                };
                let callsite = inlined.and_then(|scope| body.source_scopes[scope].inlined);
                let origin = callsite.map_or(instance, |(callee, _)| {
                    instance.instantiate_mir_and_normalize_erasing_regions(
                        tcx,
                        ty::TypingEnv::fully_monomorphized(),
                        ty::EarlyBinder::bind(tcx, callee),
                    )
                });
                let marked = providers.iter().any(|measurement| {
                    instance.instantiate_mir_and_normalize_erasing_regions(
                        tcx,
                        ty::TypingEnv::fully_monomorphized(),
                        ty::EarlyBinder::bind(tcx, measurement.provider),
                    ) == provider
                });
                if marked
                    || !is_workspace_crate(tcx, origin.def_id().krate)
                    || !reported.insert((marker.span, provider))
                {
                    continue;
                }
                let (root, hops) = reach.path(node);
                let provider_name = with_no_trimmed_paths!(provider.to_string());
                let root_name = path_str(tcx, root.def_id());
                let mut diag = struct_span_code_err!(
                    tcx.dcx(),
                    marker.span,
                    E0807,
                    "loop reachable from measurement root `{root_name}` has no \
                     `#[measure({provider_name}, name = ..)]` marker",
                );
                diag.note(format!("the loop is in `{}`", path_str(tcx, origin.def_id())));
                let &(_, root_span) = roots
                    .iter()
                    .find(|&&(candidate, _)| candidate == root)
                    .unwrap_or_else(|| bug!("`{root_name}` was walked from but is not a root"));
                diag.span_note(
                    root_span,
                    format!("`{root_name}` is a measurement root of `{provider_name}`"),
                );
                for (to, edge) in hops {
                    note_hop(tcx, &mut diag, to, edge);
                }
                if let Some((_, span)) = callsite {
                    diag.span_note(
                        span,
                        format!(
                            "`{}` is inlined into `{}` here",
                            path_str(tcx, origin.def_id()),
                            path_str(tcx, instance.def_id()),
                        ),
                    );
                }
                diag.emit();
            }
        }
    }
}
