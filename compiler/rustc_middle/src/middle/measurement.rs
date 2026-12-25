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

/// A frozen G2 stage: the pre-optimized post-LTO module of one measured instance.
#[derive(Debug)]
pub struct MeasurementStage {
    /// The module's bitcode (`snapshot.bitcode`) with its block costs.
    pub snapshot: Snapshot,
    /// SipHash-1-3 128 of `snapshot.bitcode`.
    pub ir_hash: u128,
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
    /// The (instance, region) origins each instruction carries, shaped like `blocks`. Empty sets
    /// where the function was priced for placement rather than captured.
    pub origins: Vec<Vec<BTreeSet<(u128, u128)>>>,
}

#[derive(Clone, Debug, Encodable, Decodable)]
pub struct InstructionCosts {
    pub numerators: [Option<i64>; 4],
    pub denominator: NonZeroU64,
}

/// A loop marker `#[measure(P, name = ..)]` on an event path of a block-cost provider: the
/// (instance, region) ids its instructions carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, StableHash)]
pub struct LoopRegion {
    pub provider: DefId,
    pub name: Symbol,
    pub instance: u128,
    pub region: u128,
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
