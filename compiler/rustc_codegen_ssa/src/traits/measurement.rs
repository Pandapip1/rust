use super::BackendTypes;

/// A call-site frame: the instance that makes a call and the call's identity in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeasurementFrame {
    pub instance: u128,
    pub site: u128,
}

/// The index of a source loop's iteration: the ordinal of the physical loop that binds it,
/// or a natural number when no physical loop repeats it.
#[derive(Clone, Copy, Debug)]
pub enum MeasurementIndex<N> {
    Ordinal(N),
    Natural(u32),
}

/// One axis of a point: an enclosing source loop and the instruction's iteration of it.
#[derive(Clone, Copy, Debug)]
pub struct MeasurementAxis<N> {
    pub region: u128,
    pub index: MeasurementIndex<N>,
}

/// A measurement record: the region an instruction belongs to, under the call-site frames
/// that inlined it, at one point.
#[derive(Clone, Copy, Debug)]
pub struct MeasurementRecord<'a, N> {
    pub instance: u128,
    pub region: u128,
    pub context: &'a [MeasurementFrame],
    pub point: &'a [MeasurementAxis<N>],
}

pub trait MeasurementCodegenMethods: BackendTypes {
    /// A fresh ordinal: the iteration count of one physical loop.
    fn measurement_ordinal(&self) -> Self::MeasurementNode;

    /// The `!llvm.measurement` attachment holding these records.
    fn measurement_records(&self, records: &[MeasurementRecord<'_, Self::MeasurementNode>])
    -> Self::MeasurementNode;

    /// The `!llvm.measurement.callsite` attachment of a call under these frames at this point.
    fn measurement_call_site(
        &self,
        context: &[MeasurementFrame],
        point: &[MeasurementAxis<Self::MeasurementNode>],
    ) -> Self::MeasurementNode;

    /// The origin of the entry of the function being codegened, which its allocas get.
    fn set_entry_measurement_origin(&self, records: Option<Self::MeasurementNode>);

    /// Binds each source loop to the physical loop of `llfn` headed by its block.
    fn bind_measurement_loops(
        &self,
        llfn: Self::Function,
        loops: &[(Self::BasicBlock, u128, Self::MeasurementNode)],
    );
}

pub trait MeasurementBuilderMethods: BackendTypes {
    /// The origin every instruction this builder inserts gets from now on, and the call
    /// sites every call it inserts gets.
    fn set_measurement_origin(
        &mut self,
        records: Self::MeasurementNode,
        call_sites: Option<Self::MeasurementNode>,
    );
}
