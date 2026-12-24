use std::collections::hash_map::Entry;

use rustc_data_structures::fx::FxHashMap;
use rustc_hir::attrs::{InlineAttr, MeasurementProviderKind};
use rustc_hir::attrs::lang_items::LangItem;
use rustc_hir::def_id::{DefId, LocalDefId};
use rustc_hir::{self as hir, find_attr};
use rustc_middle::middle::measurement::{MeasurementStatic, MeasurementStaticKind};
use rustc_middle::ty::{self, Ty, TyCtxt, TypeVisitableExt};
use rustc_span::Span;

pub fn check_measurement_statics(tcx: TyCtxt<'_>) {
    let mut declared: FxHashMap<(DefId, MeasurementStaticKind), Span> = FxHashMap::default();
    for (&def_id, &measurement) in &tcx.resolutions(()).measurement_statics {
        let MeasurementStatic { provider, kind, span } = measurement;
        if !find_attr!(tcx, provider, Measurement(MeasurementProviderKind::BlockCost)) {
            tcx.dcx().span_err(span, "expected a `block_cost` measurement provider");
            continue;
        }
        match declared.entry((provider, kind)) {
            Entry::Vacant(entry) => {
                entry.insert(span);
            }
            Entry::Occupied(entry) => {
                let mut err = tcx.dcx().struct_span_err(span, "duplicate measurement static");
                err.span_label(*entry.get(), "first declared here for this provider");
                err.emit();
            }
        }
        check_symbol_attributes(tcx, def_id, span);
        check_type(tcx, def_id, kind, span);
    }
}

fn check_symbol_attributes(tcx: TyCtxt<'_>, def_id: LocalDefId, span: Span) {
    if find_attr!(tcx, def_id, ExportName { .. })
        || find_attr!(tcx, def_id, LinkName { .. })
        || find_attr!(tcx, def_id, NoMangle(..))
    {
        tcx.dcx().span_err(span, "the compiler names measurement statics; remove the symbol attribute");
    }
}

fn check_type<'tcx>(tcx: TyCtxt<'tcx>, def_id: LocalDefId, kind: MeasurementStaticKind, span: Span) {
    let ty = tcx.type_of(def_id).instantiate_identity();
    if ty.references_error() {
        return;
    }
    let (expected, description): (bool, String) = match kind {
        MeasurementStaticKind::Accumulator => {
            if !find_attr!(tcx, def_id, ThreadLocal) {
                tcx.dcx().span_err(span, "a measurement accumulator must be `#[thread_local]`");
            }
            let cell = matches!(
                ty.kind(),
                ty::Adt(adt, args)
                    if tcx.is_lang_item(adt.did(), LangItem::Cell) && args.type_at(0) == tcx.types.u64
            );
            (cell, "Cell<u64>".to_owned())
        }
        MeasurementStaticKind::IrHash => (ty == tcx.types.u128, tcx.types.u128.to_string()),
        MeasurementStaticKind::Triple => {
            let str = Ty::new_static_str(tcx);
            (ty == str, str.to_string())
        }
        MeasurementStaticKind::MinIteration(_) => (ty == tcx.types.u64, tcx.types.u64.to_string()),
    };
    if !expected {
        tcx.dcx().span_err(span, format!("this measurement static must have type `{description}`, found `{ty}`"));
    }
}

pub fn check_measured_functions(tcx: TyCtxt<'_>) {
    for def_id in tcx.hir_body_owners() {
        let body = tcx.hir_body_owned_by(def_id);
        let hir::ExprKind::MeasurementRegion(provider, _, None) = body.value.kind else { continue };
        if !find_attr!(tcx, def_id, Inline(InlineAttr::Never, _)) {
            tcx.dcx().span_err(provider.span, "a measured function must be `#[inline(never)]`");
        }
    }
}
