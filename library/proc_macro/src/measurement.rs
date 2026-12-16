#[doc = "A provider that measures the compiler artifact selected by its stage."]
#[cfg_attr(not(bootstrap), lang = "measurement")]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
pub trait Measurement {
    #[doc = "The pipeline stage and artifact handles supplied to this provider."]
    #[cfg_attr(not(bootstrap), lang = "measurement_stage")]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    type Stage: Stage;

    #[doc = "The target-side Rust type of the constructed result."]
    #[cfg_attr(not(bootstrap), lang = "measurement_result")]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    type Result;

    #[doc = "Constructs the result for the concrete instantiation and its emitted copies."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    fn measure(region: <Self::Stage as Stage>::Region<'_>) -> Value;
}

#[doc = "A compiler pipeline stage and the operations available on its regions."]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
pub trait Stage: private::Sealed {
    #[doc = "A compiler-owned region handle for this stage."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    type Region<'a>;
}

#[doc = "LLVM IR after LTO and before backend preparation."]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
#[cfg_attr(not(bootstrap), lang = "measurement_optimized_ir")]
pub enum OptimizedIr {}

#[unstable(feature = "proc_macro_internals", issue = "none")]
impl private::Sealed for OptimizedIr {
    fn invoke<P: Measurement<Stage = Self>>(handle: u32) -> Value {
        P::measure(IrRegion { handle, lifetime: std::marker::PhantomData })
    }
}

#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
impl Stage for OptimizedIr {
    type Region<'a> = IrRegion<'a, Self>;
}

#[doc = "LLVM IR immediately before instruction selection."]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
#[cfg_attr(not(bootstrap), lang = "measurement_before_instruction_selection")]
pub enum BeforeInstructionSelection {}

#[unstable(feature = "proc_macro_internals", issue = "none")]
impl private::Sealed for BeforeInstructionSelection {
    fn invoke<P: Measurement<Stage = Self>>(handle: u32) -> Value {
        P::measure(IrRegion { handle, lifetime: std::marker::PhantomData })
    }
}

#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
impl Stage for BeforeInstructionSelection {
    type Region<'a> = IrRegion<'a, Self>;
}

#[doc = "The native code emitted in the final object files."]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
#[cfg_attr(not(bootstrap), lang = "measurement_machine_code")]
pub enum MachineCode {}

#[unstable(feature = "proc_macro_internals", issue = "none")]
impl private::Sealed for MachineCode {
    fn invoke<P: Measurement<Stage = Self>>(handle: u32) -> Value {
        P::measure(ObjectRegion { handle, lifetime: std::marker::PhantomData })
    }
}

#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
impl Stage for MachineCode {
    type Region<'a> = ObjectRegion<'a>;
}

#[doc = "A measured IR region in the selected compiler stage."]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
pub struct IrRegion<'a, S: Stage> {
    pub(crate) handle: u32,
    pub(crate) lifetime: std::marker::PhantomData<(&'a mut &'a (), S)>,
}

#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
impl<S: Stage> !Send for IrRegion<'_, S> {}
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
impl<S: Stage> !Sync for IrRegion<'_, S> {}

macro_rules! handle {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
        pub struct $name<'a> {
            pub(crate) handle: u32,
            pub(crate) lifetime: std::marker::PhantomData<&'a mut &'a ()>,
        }
        #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
        impl !Send for $name<'_> {}
        #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
        impl !Sync for $name<'_> {}
    };
}

handle!(ObjectRegion, "A measured region in the emitted native objects.");
handle!(ObjectCopy, "An emitted copy of a concrete instantiation.");
handle!(ObjectBlock, "A native block contributing to the measured region.");
handle!(IrSnapshot, "A complete immutable module captured at the observation point.");
handle!(IrFunction, "A function with instruction costs captured at this observation point.");
handle!(IrBlock, "A basic block in a captured IR function.");
handle!(IrInstruction, "An instruction in an observed basic block.");

macro_rules! children {
    ($method:ident, $child:ident, $rpc:ident, $doc:literal) => {
        #[doc = $doc]
        #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
        pub fn $method(&self) -> impl Iterator<Item = $child<'a>> {
            crate::bridge::client::Methods::$rpc(self.handle).into_iter().map(|handle| $child {
                handle,
                lifetime: std::marker::PhantomData,
            }).collect::<Vec<_>>().into_iter()
        }
    };
}

impl<'a> ObjectRegion<'a> {
    children!(copies, ObjectCopy, object_copies, "The emitted copies of the concrete instance.");
}

impl<'a> ObjectCopy<'a> {
    children!(blocks, ObjectBlock, object_blocks, "The contributing native blocks.");
}

impl ObjectBlock<'_> {
    #[doc = "Reads the emitted bytes of this native block."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub fn bytes(&self) -> Vec<u8> {
        crate::bridge::client::Methods::object_block_bytes(self.handle)
    }
}

impl<'a, S: Stage> IrRegion<'a, S> {
    children!(snapshots, IrSnapshot, ir_snapshots, "The captures for this region.");
}

impl<'a> IrSnapshot<'a> {
    #[doc = "The original LLVM module identifier bytes."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub fn module_identifier(&self) -> Vec<u8> {
        crate::bridge::client::Methods::ir_module_identifier(self.handle)
    }

    children!(functions, IrFunction, ir_functions, "The functions observed in this capture.");

    #[doc = "Reads the complete stage bitcode for this observation."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub fn bitcode(&self) -> Vec<u8> {
        crate::bridge::client::Methods::ir_bitcode(self.handle)
    }
}

impl<'a> IrFunction<'a> {
    #[doc = "The original symbol bytes of this observed function."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub fn symbol(&self) -> Vec<u8> {
        crate::bridge::client::Methods::ir_function_symbol(self.handle)
    }

    #[doc = "The function's index in the complete captured LLVM module."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub fn module_index(&self) -> usize {
        crate::bridge::client::Methods::ir_function_module_index(self.handle)
    }

    children!(blocks, IrBlock, ir_blocks, "The IR blocks in the observed function.");
}

impl<'a> IrBlock<'a> {
    children!(instructions, IrInstruction, ir_instructions, "The instructions in program order.");
}

impl IrInstruction<'_> {
    #[doc = "Reads the exact cost observed for this instruction, if the target supplied one."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub fn cost(&self, kind: CostKind) -> Option<Cost> {
        crate::bridge::client::Methods::ir_cost(self.handle, kind).map(|(numerator, denominator)| {
            Cost { numerator, denominator: std::num::NonZero::new(denominator).expect("zero target cost denominator") }
        })
    }
}

#[doc = "The target transform analysis cost requested for an LLVM IR instruction."]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
pub enum CostKind {
    #[doc = "Reciprocal throughput."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    ReciprocalThroughput,
    #[doc = "Instruction latency."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    Latency,
    #[doc = "Instruction code size."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    CodeSize,
    #[doc = "The target model's combined size and latency cost."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    SizeAndLatency,
}

#[doc = "An available cost in native target-model units."]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
pub struct Cost {
    #[doc = "The signed scaled cost returned by the target model."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub numerator: i64,
    #[doc = "The positive native scale of the target cost model."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub denominator: std::num::NonZero<u64>,
}

pub(crate) fn invoke<P: Measurement>(handle: u32) -> Value {
    <P::Stage as private::Sealed>::invoke::<P>(handle)
}

mod private {
    use super::{Measurement, Value};

    #[unstable(feature = "proc_macro_internals", issue = "none")]
    pub trait Sealed: Sized {
        #[unstable(feature = "proc_macro_internals", issue = "none")]
        fn invoke<P: Measurement<Stage = Self>>(handle: u32) -> Value;
    }
}

#[doc = "A value constructed against the associated result type on the compilation target."]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
pub enum Value {
    #[doc = "The target scalar's bit pattern, zero-extended to 128 bits."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    Scalar(u128),
    #[doc = "Fields of a product or elements of an array, in declaration order."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    Fields(Vec<Value>),
    #[doc = "The target variant index and its field values in declaration order."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    Variant((u32, Vec<Value>)),
}
