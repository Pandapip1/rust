use proc_macro::measurement::{
    BeforeInstructionSelection, CostKind, IrRegion, MachineCode, Measurement, ObjectRegion,
    OptimizedIr, Stage, Value,
};

#[measurement]
pub struct Size;

impl Measurement for Size {
    type Stage = MachineCode;
    type Result = usize;

    fn measure(region: ObjectRegion) -> Value {
        let mut bytes = 0_u128;
        for copy in region.copies() {
            for block in copy.blocks() {
                bytes += block.bytes().len() as u128;
            }
        }
        Value::Scalar(bytes)
    }
}

#[measurement]
pub struct Blocks;

impl Measurement for Blocks {
    type Stage = MachineCode;
    type Result = u64;

    fn measure(region: ObjectRegion) -> Value {
        let mut count = 0_u128;
        for copy in region.copies() {
            for _ in copy.blocks() {
                count += 1;
            }
        }
        Value::Scalar(count)
    }
}

fn inspect<S: Stage>(region: IrRegion<S>) -> Value {
    let mut instructions = 0_u128;
    let mut available = 0_u128;
    let mut unavailable = 0_u128;
    let mut numerator = 0_i128;
    for snapshot in region.snapshots() {
        assert!(!snapshot.bitcode().is_empty());
        for function in snapshot.functions() {
            for block in function.blocks() {
                for instruction in block.instructions() {
                    instructions += 1;
                    for kind in [
                        CostKind::ReciprocalThroughput,
                        CostKind::Latency,
                        CostKind::CodeSize,
                        CostKind::SizeAndLatency,
                    ] {
                        match instruction.cost(kind) {
                            Some(cost) => {
                                assert_eq!(cost.denominator.get(), 4);
                                available += 1;
                                numerator += i128::from(cost.numerator);
                            }
                            None => unavailable += 1,
                        }
                    }
                }
            }
        }
    }
    Value::Fields(vec![
        Value::Scalar(instructions),
        Value::Scalar(available),
        Value::Scalar(unavailable),
        Value::Scalar(numerator as u128),
    ])
}

#[measurement]
pub struct Optimized;

impl Measurement for Optimized {
    type Stage = OptimizedIr;
    type Result = (u64, u64, u64, i128);

    fn measure(region: IrRegion<OptimizedIr>) -> Value {
        inspect(region)
    }
}

#[measurement]
pub struct BeforeSelection;

impl Measurement for BeforeSelection {
    type Stage = BeforeInstructionSelection;
    type Result = (u64, u64, u64, i128);

    fn measure(region: IrRegion<BeforeInstructionSelection>) -> Value {
        inspect(region)
    }
}

#[measurement]
pub struct Scaled<T, const N: usize>(std::marker::PhantomData<T>);

impl<T, const N: usize> Measurement for Scaled<T, N> {
    type Stage = MachineCode;
    type Result = usize;

    fn measure(region: ObjectRegion) -> Value {
        let mut bytes = 0_u128;
        for copy in region.copies() {
            for block in copy.blocks() {
                bytes += block.bytes().len() as u128;
            }
        }
        Value::Scalar(bytes * N as u128)
    }
}

#[measurement]
pub struct ByteCount(usize);

impl Measurement for ByteCount {
    type Stage = MachineCode;
    type Result = Self;

    fn measure(region: ObjectRegion) -> Value {
        Value::Fields(vec![Size::measure(region)])
    }
}

std::thread_local! {
    static DROPPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl ByteCount {
    #[inline(never)]
    pub fn dropped() -> usize {
        DROPPED.get()
    }
}

impl AsRef<usize> for ByteCount {
    #[inline(never)]
    fn as_ref(&self) -> &usize {
        &self.0
    }
}

impl Drop for ByteCount {
    #[inline(never)]
    fn drop(&mut self) {
        DROPPED.set(DROPPED.get() + self.0);
    }
}

#[measurement]
pub struct BadVariant;

impl Measurement for BadVariant {
    type Stage = MachineCode;
    type Result = Option<u8>;

    fn measure(_: ObjectRegion) -> Value {
        Value::Variant((u32::MAX, vec![]))
    }
}

#[measurement]
pub struct BadBool;

impl Measurement for BadBool {
    type Stage = MachineCode;
    type Result = bool;

    fn measure(_: ObjectRegion) -> Value {
        Value::Scalar(2)
    }
}
