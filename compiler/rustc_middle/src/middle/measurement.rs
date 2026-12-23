use std::collections::BTreeSet;
use std::num::NonZeroU64;

use rustc_hir::def_id::{CrateNum, DefId, LOCAL_CRATE, StableCrateId};
use rustc_macros::{Decodable, Encodable, StableHash};
use rustc_session::config::CrateType;
use rustc_span::{Span, Symbol};

use crate::ty::TyCtxt;

/// Whether `cnum` is one of the crates `-Z measurement-workspace` names: its StableCrateId is the
/// one rustc derives from that entry's crate name and metadata.
pub fn is_workspace_crate(tcx: TyCtxt<'_>, cnum: CrateNum) -> bool {
    let is_exe = cnum == LOCAL_CRATE && tcx.crate_types().contains(&CrateType::Executable);
    let stable_crate_id = tcx.stable_crate_id(cnum);
    tcx.sess.opts.unstable_opts.measurement_workspace.iter().any(|entry| {
        StableCrateId::new(
            Symbol::intern(&entry.crate_name),
            is_exe,
            vec![entry.metadata.clone()],
            tcx.sess.cfg_version,
        ) == stable_crate_id
    })
}

#[derive(Debug, Default, Encodable, Decodable)]
pub struct IrObservations {
    pub requested_optimized: BTreeSet<(u128, u128)>,
    pub optimized: Observed<Option<Snapshot>>,
}

#[derive(Debug, Default, Encodable, Decodable)]
pub enum Observed<T> {
    #[default]
    NotReached,
    Complete(T),
}

#[derive(Debug, Encodable, Decodable)]
pub struct Snapshot {
    pub module_identifier: Vec<u8>,
    pub origins: BTreeSet<(u128, u128)>,
    pub bitcode: Vec<u8>,
    pub functions: Vec<FunctionCosts>,
}

#[derive(Debug, Encodable, Decodable)]
pub struct FunctionCosts {
    pub module_index: usize,
    pub symbol: Vec<u8>,
    pub blocks: Vec<Vec<InstructionCosts>>,
}

#[derive(Debug, Encodable, Decodable)]
pub struct InstructionCosts {
    pub numerators: [Option<i64>; 4],
    pub denominator: NonZeroU64,
}



impl IrObservations {
    pub fn snapshots_for(&self, origin: (u128, u128)) -> Result<Vec<&Snapshot>, &'static str> {
        if !self.requested_optimized.contains(&origin) {
            return Err("this region was not included in the observation request");
        }
        match &self.optimized {
            Observed::Complete(snapshot) => {
                Ok(snapshot.iter().filter(|snapshot| snapshot.origins.contains(&origin)).collect())
            }
            Observed::NotReached => Err("the optimized post-LTO IR stage has not completed"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, StableHash)]
pub enum MeasurementStaticKind {
    Accumulator,
    IrHash,
    Triple,
    MinIteration(Symbol),
}

#[derive(Clone, Copy, Debug, StableHash)]
pub struct MeasurementStatic {
    pub provider: DefId,
    pub kind: MeasurementStaticKind,
    pub span: Span,
}
