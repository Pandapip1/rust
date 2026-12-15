use rustc_data_structures::fingerprint::Fingerprint;
use rustc_data_structures::stable_hash::{StableHash, StableHasher};
use rustc_macros::StableHash;

use super::{MeasurementRegionKind, SourceScope};
use crate::ty::{Instance, TyCtxt};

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

#[derive(StableHash)]
enum Identity<'tcx> {
    Instance(Instance<'tcx>),
    Region(Instance<'tcx>, Region),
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
