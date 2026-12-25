use rustc_data_structures::fingerprint::Fingerprint;
use rustc_data_structures::stable_hash::{StableHash, StableHasher};
use rustc_macros::StableHash;
use rustc_errors::ErrorGuaranteed;

use rustc_span::{Ident, Span};

use super::{
    Body, CallSite, MeasurementKey, MeasurementRegionKind, OUTERMOST_SOURCE_SCOPE, SourceScope,
    UnwindTerminateReason,
};
use crate::ty::{self, Instance, TyCtxt};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, StableHash)]
pub enum Region {
    Function,
    Loop(SourceScope),
}

impl MeasurementRegionKind<'_> {
    pub fn origin(&self) -> Region {
        match self {
            Self::Function { .. } => Region::Function,
            Self::Loop { origin, .. } => Region::Loop(*origin),
        }
    }
}

/// A call made by an instance: a call-producing MIR terminator, or a call codegen adds.
#[derive(Clone, Copy, Debug, Eq, PartialEq, StableHash)]
pub enum Site {
    Mir(CallSite),
    Terminate(UnwindTerminateReason),
}

/// A function codegen introduces without a Rust instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq, StableHash)]
pub enum CompilerFunction {
    /// The C `main` that calls the Rust entry point.
    EntryWrapper,
}

#[derive(StableHash)]
enum Identity<'tcx> {
    Instance(Instance<'tcx>),
    Region(Instance<'tcx>, Region),
    Site(Instance<'tcx>, Site),
    CompilerInstance(CompilerFunction),
    CompilerRegion(CompilerFunction),
    CompilerSite(CompilerFunction, u32),
}

impl Identity<'_> {
    fn fingerprint(self, tcx: TyCtxt<'_>) -> Fingerprint {
        tcx.with_stable_hashing_context(|mut hcx| {
            let mut hasher = StableHasher::new();
            self.stable_hash(&mut hcx, &mut hasher);
            hasher.finish()
        })
    }
}

pub fn instance_id<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>) -> Fingerprint {
    Identity::Instance(instance).fingerprint(tcx)
}

pub fn region_id<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>, region: Region) -> Fingerprint {
    Identity::Region(instance, region).fingerprint(tcx)
}

pub fn site_id<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>, site: Site) -> Fingerprint {
    Identity::Site(instance, site).fingerprint(tcx)
}

pub fn compiler_instance_id(tcx: TyCtxt<'_>, function: CompilerFunction) -> Fingerprint {
    Identity::CompilerInstance(function).fingerprint(tcx)
}

pub fn compiler_region_id(tcx: TyCtxt<'_>, function: CompilerFunction) -> Fingerprint {
    Identity::CompilerRegion(function).fingerprint(tcx)
}

/// The `index`th call a compiler-introduced function makes.
pub fn compiler_site_id(tcx: TyCtxt<'_>, function: CompilerFunction, index: u32) -> Fingerprint {
    Identity::CompilerSite(function, index).fingerprint(tcx)
}

/// The 128-bit value of an identity, as LLVM metadata and the measurement tools carry it.
pub fn id(fingerprint: Fingerprint) -> u128 {
    u128::from_le_bytes(fingerprint.to_le_bytes())
}

#[derive(Clone, Copy, Debug, StableHash)]
pub struct Declaration<'tcx> {
    pub root: SourceScope,
    pub key: MeasurementKey<'tcx>,
    pub region: Region,
    pub span: Span,
}

pub fn visit_declarations<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    body: &Body<'tcx>,
    mut visit: impl FnMut(Declaration<'tcx>),
) {
    let env = ty::TypingEnv::fully_monomorphized();
    for marker in &body.measurement_regions {
        let scope = &body.source_scopes[marker.scope];
        let root = if scope.inlined.is_some() {
            marker.scope
        } else {
            scope.inlined_parent_scope.unwrap_or(OUTERMOST_SOURCE_SCOPE)
        };
        let target = root.inlined_instance(&body.source_scopes).map_or(instance, |callee| {
            instance.instantiate_mir_and_normalize_erasing_regions(
                tcx, env, ty::EarlyBinder::bind(tcx, callee),
            )
        });
        let mut emit = |provider, name: Option<Ident>, span| {
            let provider = instance.instantiate_mir_and_normalize_erasing_regions(
                tcx, env, ty::EarlyBinder::bind(tcx, provider),
            );
            visit(Declaration {
                root,
                key: MeasurementKey::new(provider, target, name),
                region: marker.kind.origin(),
                span,
            });
        };
        match &marker.kind {
            MeasurementRegionKind::Function { provider } => emit(*provider, None, marker.span),
            MeasurementRegionKind::Loop { providers, .. } => {
                for provider in providers {
                    emit(provider.provider, Some(provider.name), provider.span);
                }
            }
        }
    }
}

pub fn require_local_declaration<'tcx>(
    tcx: TyCtxt<'tcx>,
    key: MeasurementKey<'tcx>,
    span: Span,
) -> Result<Declaration<'tcx>, ErrorGuaranteed> {
    tcx.measurement_declarations(key.target)?
        .iter()
        .find(|decl| decl.root == OUTERMOST_SOURCE_SCOPE && decl.key == key)
        .copied()
        .ok_or_else(|| {
        let region = key.region.map_or_else(
            || "the function".to_owned(),
            |(name, _)| format!("loop `{name}`"),
        );
        tcx.dcx().span_err(span, format!(
            "no matching measurement annotation for `{}` on {region} in `{}`",
            key.provider, key.target,
        ))
    })
}
