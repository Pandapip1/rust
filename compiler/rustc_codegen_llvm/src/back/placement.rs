use std::collections::BTreeSet;
use std::ffi::c_void;

use rustc_codegen_ssa::back::write::CodegenContext;
use rustc_codegen_ssa::block_cost::BlockCostRun;
use rustc_codegen_ssa::measurement::InstructionCosts;

use crate::context::to_llvm_tls_model;
use crate::llvm;

pub(crate) struct MeasurementReach(&'static mut llvm::MeasurementReach);

unsafe impl Send for MeasurementReach {}
unsafe impl Sync for MeasurementReach {}

impl Drop for MeasurementReach {
    fn drop(&mut self) {
        unsafe { llvm::LLVMRustFreeMeasurementReach(&mut *(self.0 as *mut _)) }
    }
}

impl MeasurementReach {
    pub(crate) fn of_thin_index(cgcx: &CodegenContext, data: &llvm::ThinLTOData) -> Self {
        let (names, lens) = accumulators(cgcx);
        Self(unsafe {
            llvm::LLVMRustThinLTOMeasurementReach(data, names.as_ptr(), lens.as_ptr(), names.len())
        })
    }

    pub(crate) fn of_modules(cgcx: &CodegenContext, modules: &[&llvm::Module]) -> Option<Self> {
        let (names, lens) = accumulators(cgcx);
        unsafe {
            llvm::LLVMRustModulesMeasurementReach(
                modules.as_ptr(),
                modules.len(),
                names.as_ptr(),
                lens.as_ptr(),
                names.len(),
            )
        }
        .map(Self)
    }

    pub(crate) fn module_reach(
        &self,
        data: &llvm::ThinLTOData,
        module: *const libc::c_char,
    ) -> BTreeSet<(usize, u64)> {
        unsafe extern "C" fn collect(raw: *mut c_void, provider: usize, guid: u64) {
            unsafe { &mut *raw.cast::<BTreeSet<(usize, u64)>>() }.insert((provider, guid));
        }
        let mut reached = BTreeSet::new();
        unsafe {
            llvm::LLVMRustVisitModuleMeasurementReach(
                &*self.0,
                data,
                module,
                std::ptr::from_mut(&mut reached).cast(),
                collect,
            )
        };
        reached
    }

    fn reaches(&self, provider: usize, function: &llvm::Value) -> bool {
        unsafe { llvm::LLVMRustMeasurementReaches(&*self.0, provider, function) }
    }
}

struct ByteLoops(&'static mut llvm::MeasurementByteLoops);

impl Drop for ByteLoops {
    fn drop(&mut self) {
        unsafe { llvm::LLVMRustFreeMeasurementByteLoops(&mut *(self.0 as *mut _)) }
    }
}

impl ByteLoops {
    fn new(llmod: &llvm::Module) -> Result<Self, String> {
        unsafe { llvm::LLVMRustBuildMeasurementByteLoops(llmod) }.map(Self).ok_or_else(|| {
            format!(
                "building the measurement byte loops: {}",
                llvm::last_error().unwrap_or_default()
            )
        })
    }

    fn costs(
        &self,
        price: impl Fn(&[InstructionCosts]) -> Result<u64, String>,
    ) -> Result<ProviderByteCosts, String> {
        use llvm::MeasurementByteLoop::*;
        let per_byte = |kind| {
            self.loop_cost(format_args!("{kind:?}"), &price, |context, visit| unsafe {
                llvm::LLVMRustMeasurementByteLoopFunction(&*self.0, kind, context, visit)
            })
        };
        let fixed = llvm::ByteCosts {
            copy: per_byte(Copy)?,
            move_forward: per_byte(MoveForward)?,
            move_backward: per_byte(MoveBackward)?,
            set: per_byte(Set)?,
            compare: per_byte(Compare)?,
        };
        let patterns = (0..unsafe { llvm::LLVMRustMeasurementPatternLoopCount(&*self.0) })
            .map(|pattern| {
                self.loop_cost(
                    format_args!("memset.pattern {pattern}"),
                    &price,
                    |context, visit| unsafe {
                        llvm::LLVMRustMeasurementPatternLoopFunction(
                            &*self.0, pattern, context, visit,
                        )
                    },
                )
            })
            .collect::<Result<_, String>>()?;
        Ok(ProviderByteCosts { fixed, patterns })
    }

    fn loop_cost<'a>(
        &'a self,
        name: std::fmt::Arguments<'_>,
        price: impl Fn(&[InstructionCosts]) -> Result<u64, String>,
        function: impl FnOnce(*mut c_void, unsafe extern "C" fn(*mut c_void, usize)) -> &'a llvm::Value,
    ) -> Result<u64, String> {
        unsafe extern "C" fn collect(raw: *mut c_void, block: usize) {
            unsafe { &mut *raw.cast::<Vec<usize>>() }.push(block);
        }
        let mut blocks = Vec::new();
        let function = function(std::ptr::from_mut(&mut blocks).cast(), collect);
        let priced = super::measurement::function_costs(0, function)?;
        blocks.into_iter().try_fold(0_u64, |sum, block| {
            let cost = price(&priced.blocks[block])
                .map_err(|error| format!("pricing the {name} loop: {error}"))?;
            sum.checked_add(cost)
                .ok_or_else(|| format!("the {name} loop costs more than u64::MAX per unit"))
        })
    }
}

struct ProviderByteCosts {
    fixed: llvm::ByteCosts,
    patterns: Vec<u64>,
}

fn accumulators(cgcx: &CodegenContext) -> (Vec<*const libc::c_char>, Vec<usize>) {
    cgcx.measurement_placement
        .providers
        .iter()
        .map(|provider| (provider.accumulator.as_ptr().cast(), provider.accumulator.len()))
        .unzip()
}

pub(crate) fn place(
    cgcx: &CodegenContext,
    llmod: &llvm::Module,
    reach: &MeasurementReach,
) -> Result<(), String> {
    let placement = &*cgcx.measurement_placement;
    if placement.providers.is_empty() {
        return Ok(());
    }
    let run = BlockCostRun { cross_thread: placement.cross_thread, backtrace: placement.backtrace };
    let mode = to_llvm_tls_model(placement.tls_model);
    let providers = placement
        .providers
        .iter()
        .map(|provider| {
            let client = provider.host.client().map_err(|error| {
                format!("loading measurement provider `{}`: {error}", provider.provider)
            })?;
            let accumulator = unsafe {
                llvm::LLVMRustMeasurementAccumulator(
                    llmod,
                    provider.accumulator.as_ptr().cast(),
                    provider.accumulator.len(),
                    mode,
                )
            };
            Ok((provider.provider.as_str(), client, accumulator))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let byte_loops = ByteLoops::new(llmod)?;
    let byte_costs = providers
        .iter()
        .map(|&(provider, ref client, _)| {
            byte_loops.costs(|instructions| run.cost(client, provider, instructions))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut reached_accumulators = Vec::with_capacity(providers.len());
    let mut reached_byte_costs = Vec::with_capacity(providers.len());
    let mut reached_pattern_costs = Vec::new();
    let mut accumulators = Vec::with_capacity(providers.len());
    let mut costs = Vec::with_capacity(providers.len());
    let mut reached = Vec::with_capacity(providers.len());
    let mut next = unsafe { llvm::LLVMGetFirstFunction(llmod) };
    while let Some(function) = next {
        reached.clear();
        reached.extend(
            providers.iter().enumerate().filter(|&(index, _)| reach.reaches(index, function)),
        );
        if !reached.is_empty() && unsafe { llvm::LLVMCountBasicBlocks(function) } != 0 {
            let priced = super::measurement::function_costs(0, function)?;
            let symbol = String::from_utf8_lossy(&priced.symbol);
            let mut block = Some(unsafe { llvm::LLVMGetFirstBasicBlock(function) });
            for (index, instructions) in priced.blocks.iter().enumerate() {
                let current = block.ok_or_else(|| {
                    format!("placing measurements in {symbol}: missing block {index}")
                })?;
                accumulators.clear();
                costs.clear();
                for &(_, &(provider, ref client, accumulator)) in &reached {
                    let cost = run
                        .cost(client, provider, instructions)
                        .map_err(|error| format!("pricing block {index} of {symbol}: {error}"))?;
                    accumulators.push(accumulator);
                    costs.push(cost);
                }
                unsafe {
                    llvm::LLVMRustSetBlockCosts(
                        current,
                        accumulators.as_ptr(),
                        costs.as_ptr(),
                        accumulators.len(),
                    )
                };
                block = unsafe { llvm::LLVMGetNextBasicBlock(current) };
            }
            reached_accumulators.clear();
            reached_byte_costs.clear();
            reached_pattern_costs.clear();
            for &(index, &(_, _, accumulator)) in &reached {
                reached_accumulators.push(accumulator);
                reached_byte_costs.push(byte_costs[index].fixed);
                reached_pattern_costs.extend_from_slice(&byte_costs[index].patterns);
            }
            unsafe {
                llvm::LLVMRustSetByteCosts(
                    function,
                    &*byte_loops.0,
                    reached_accumulators.as_ptr(),
                    reached_byte_costs.as_ptr(),
                    reached_pattern_costs.as_ptr(),
                    reached_accumulators.len(),
                )
            };
        }
        next = unsafe { llvm::LLVMGetNextFunction(function) };
    }
    unsafe { llvm::LLVMRustPlaceMeasurements(llmod) };
    Ok(())
}
