use std::collections::BTreeSet;
use std::ffi::c_void;

use rustc_codegen_ssa::back::write::CodegenContext;
use rustc_codegen_ssa::block_cost::BlockCostRun;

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

    pub(crate) fn of_module(cgcx: &CodegenContext, llmod: &llvm::Module) -> Self {
        let (names, lens) = accumulators(cgcx);
        Self(unsafe {
            llvm::LLVMRustModuleMeasurementReach(llmod, names.as_ptr(), lens.as_ptr(), names.len())
        })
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
                let current =
                    block.ok_or_else(|| format!("placing measurements in {symbol}: missing block {index}"))?;
                accumulators.clear();
                costs.clear();
                for &(_, &(provider, ref client, accumulator)) in &reached {
                    let cost = run.cost(client, provider, instructions).map_err(|error| {
                        format!("pricing block {index} of {symbol}: {error}")
                    })?;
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
        }
        next = unsafe { llvm::LLVMGetNextFunction(function) };
    }
    unsafe { llvm::LLVMRustPlaceMeasurements(llmod) };
    Ok(())
}
