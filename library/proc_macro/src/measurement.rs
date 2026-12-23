#[doc = "A provider that measures a region of the optimized post-LTO LLVM IR."]
#[cfg_attr(not(bootstrap), lang = "measurement")]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
pub trait Measurement {
    #[doc = "The target-side Rust type of the constructed result."]
    #[cfg_attr(not(bootstrap), lang = "measurement_result")]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    type Result;

    #[doc = "Constructs the result for the concrete instantiation and its emitted copies."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    fn measure(region: IrRegion<'_>) -> Value;
}

#[doc = "A provider that prices each block of the optimized post-LTO LLVM IR for the compiler-placed accumulator adds."]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
pub trait BlockCost {
    #[doc = "The cost the accumulator adds for one execution of the block, before any adds are placed."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    fn block_cost(block: IrBlock<'_>) -> u64;
}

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

handle!(IrRegion, "A measured region of the optimized post-LTO LLVM IR.");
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

impl<'a> IrRegion<'a> {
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
    #[doc = "Reads the exact cost of this instruction, if the cost model supplies one."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub fn cost(&self, kind: CostKind) -> Option<Cost> {
        crate::bridge::client::Methods::ir_cost(self.handle, kind).map(|(numerator, denominator)| {
            Cost { numerator, denominator: std::num::NonZero::new(denominator).expect("zero target cost denominator") }
        })
    }
}

#[doc = "The cost kind requested from the target-independent LLVM cost model (TTI from the module data layout alone)."]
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
    #[doc = "The cost model's combined size and latency cost."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    SizeAndLatency,
}

#[doc = "An available cost in units of the target-independent LLVM cost model."]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
pub struct Cost {
    #[doc = "The signed scaled cost returned by the cost model."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub numerator: i64,
    #[doc = "The positive scale of the cost model."]
    #[stable(feature = "measured", since = "CURRENT_RUSTC_VERSION")]
    pub denominator: std::num::NonZero<u64>,
}

pub(crate) fn invoke<P: Measurement>(handle: u32) -> Value {
    P::measure(IrRegion { handle, lifetime: std::marker::PhantomData })
}

pub(crate) fn invoke_block_cost<P: BlockCost>(handle: u32) -> u64 {
    P::block_cost(IrBlock { handle, lifetime: std::marker::PhantomData })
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
