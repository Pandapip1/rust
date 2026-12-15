//! This implements a single query, `check_mono_fn`, that gets fired for each
//! monomorphization of all functions. This lets us implement monomorphization-time
//! checks in a way that is friendly to incremental compilation.

use rustc_data_structures::fx::FxHashMap;
use rustc_errors::ErrorGuaranteed;
use rustc_middle::mir::measurement::{self, Declaration};
use rustc_middle::query::Providers;
use rustc_middle::ty::{Instance, TyCtxt};

mod abi_check;
mod move_check;

fn check_mono_item<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>) {
    let body = tcx.instance_mir(instance.def);
    abi_check::check_feature_dependent_abi(tcx, instance, body);
    move_check::check_moves(tcx, instance, body);
    let _ = tcx.measurement_declarations(instance);
}

fn measurement_declarations<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
) -> Result<&'tcx [Declaration<'tcx>], ErrorGuaranteed> {
    if !tcx.is_mir_available(instance.def_id()) {
        return Ok(&[]);
    }
    let body = tcx.instance_mir(instance.def);
    let mut seen = FxHashMap::default();
    let mut declarations = Vec::new();
    let mut error = None;
    measurement::visit_declarations(tcx, instance, body, |decl| {
        match seen.entry((decl.root, decl.key)) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(decl.span);
                declarations.push(decl);
            }
            std::collections::hash_map::Entry::Occupied(entry) => {
                let mut err = tcx.dcx().struct_span_err(
                    decl.span,
                    format!("duplicate measurement for `{}` in `{}`", decl.key.provider, decl.key.target),
                );
                err.span_label(*entry.get(), "first declared here for this provider");
                error = Some(err.emit());
            }
        }
    });
    match error {
        Some(guarantee) => Err(guarantee),
        None => Ok(tcx.arena.alloc_from_iter(declarations)),
    }
}

pub(super) fn provide(providers: &mut Providers) {
    *providers = Providers { check_mono_item, measurement_declarations, ..*providers }
}
