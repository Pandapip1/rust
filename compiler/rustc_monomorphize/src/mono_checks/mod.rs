//! This implements a single query, `check_mono_fn`, that gets fired for each
//! monomorphization of all functions. This lets us implement monomorphization-time
//! checks in a way that is friendly to incremental compilation.

use rustc_data_structures::fx::FxHashMap;
use rustc_middle::mir::{Body, MeasurementRegionKind, OUTERMOST_SOURCE_SCOPE};
use rustc_middle::query::Providers;
use rustc_middle::ty::{self, Instance, TyCtxt};
use rustc_span::{Ident, Span};

mod abi_check;
mod move_check;

fn check_mono_item<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>) {
    let body = tcx.instance_mir(instance.def);
    abi_check::check_feature_dependent_abi(tcx, instance, body);
    move_check::check_moves(tcx, instance, body);
    check_measurements(tcx, instance, body);
}

fn check_measurements<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>, body: &Body<'tcx>) {
    let mut seen = FxHashMap::default();
    for marker in &body.measurement_regions {
        let scope = &body.source_scopes[marker.scope];
        let root = if scope.inlined.is_some() {
            marker.scope
        } else {
            scope.inlined_parent_scope.unwrap_or(OUTERMOST_SOURCE_SCOPE)
        };
        let mut check = |provider: ty::Ty<'tcx>, name: Option<Ident>, span: Span| {
            let provider = instance.instantiate_mir_and_normalize_erasing_regions(
                tcx,
                ty::TypingEnv::fully_monomorphized(),
                ty::EarlyBinder::bind(tcx, provider),
            );
            let first = seen.entry((root, provider, name));
            match first {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(span);
                }
                std::collections::hash_map::Entry::Occupied(entry) => {
                    let mut err = tcx.dcx().struct_span_err(
                        span,
                        format!("duplicate measurement for `{provider}` in `{instance}`"),
                    );
                    err.span_label(*entry.get(), "first declared here for this provider");
                    err.emit();
                }
            }
        };
        match &marker.kind {
            MeasurementRegionKind::Function { provider } => check(*provider, None, marker.span),
            MeasurementRegionKind::Loop { providers, .. } => {
                for provider in providers {
                    check(provider.provider, Some(provider.name), provider.span);
                }
            }
        }
    }
}

pub(super) fn provide(providers: &mut Providers) {
    *providers = Providers { check_mono_item, ..*providers }
}
