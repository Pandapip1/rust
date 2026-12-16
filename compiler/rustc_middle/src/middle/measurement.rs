use std::collections::BTreeSet;
use std::num::NonZeroU64;

use rustc_macros::{Decodable, Encodable};

#[derive(Debug, Default, Encodable, Decodable)]
pub struct IrObservations {
    pub requested_optimized: BTreeSet<(u128, u128)>,
    pub requested_before_isel: BTreeSet<(u128, u128)>,
    pub optimized: Observed<Option<Snapshot>>,
    pub before_isel: Observed<Vec<Snapshot>>,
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
    pub subtarget: Option<FunctionSubtarget>,
    pub blocks: Vec<Vec<InstructionCosts>>,
}

#[derive(Debug, Encodable, Decodable)]
pub struct FunctionSubtarget {
    pub triple: Vec<u8>,
    pub cpu: Vec<u8>,
    pub tune_cpu: Vec<u8>,
    pub features: Vec<u8>,
    pub feature_bits: Vec<u8>,
}

#[derive(Debug, Encodable, Decodable)]
pub struct InstructionCosts {
    pub numerators: [Option<i64>; 4],
    pub denominator: NonZeroU64,
}



#[derive(Clone, Copy)]
pub enum IrStage {
    Optimized,
    BeforeInstructionSelection,
}

impl IrObservations {
    pub fn snapshots_for(
        &self, stage: IrStage, origin: (u128, u128),
    ) -> Result<Vec<&Snapshot>, &'static str> {
        let requested = match stage {
            IrStage::Optimized => &self.requested_optimized,
            IrStage::BeforeInstructionSelection => &self.requested_before_isel,
        };
        if !requested.contains(&origin) {
            return Err("this region was not included in the observation request");
        }
        match stage {
            IrStage::Optimized => match &self.optimized {
                Observed::Complete(snapshot) => {
                    Ok(snapshot.iter().filter(|snapshot| snapshot.origins.contains(&origin)).collect())
                }
                Observed::NotReached => Err("the optimized post-LTO IR stage has not completed"),
            },
            IrStage::BeforeInstructionSelection => match &self.before_isel {
                Observed::Complete(snapshots) => {
                    Ok(snapshots.iter().filter(|snapshot| snapshot.origins.contains(&origin)).collect())
                }
                Observed::NotReached => Err("the pre-instruction-selection stage has not completed"),
            },
        }
    }
}
