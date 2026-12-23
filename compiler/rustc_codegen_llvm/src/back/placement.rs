use rustc_codegen_ssa::back::write::CodegenContext;
use rustc_codegen_ssa::block_cost::BlockCostRun;

use crate::context::to_llvm_tls_model;
use crate::llvm;

pub(crate) fn place(cgcx: &CodegenContext, llmod: &llvm::Module) -> Result<(), String> {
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
    let mut next = unsafe { llvm::LLVMGetFirstFunction(llmod) };
    while let Some(function) = next {
        if unsafe { llvm::LLVMCountBasicBlocks(function) } != 0 {
            let priced = super::measurement::function_costs(0, function)?;
            let symbol = String::from_utf8_lossy(&priced.symbol);
            let mut block = Some(unsafe { llvm::LLVMGetFirstBasicBlock(function) });
            for (index, instructions) in priced.blocks.iter().enumerate() {
                let current =
                    block.ok_or_else(|| format!("placing measurements in {symbol}: missing block {index}"))?;
                accumulators.clear();
                costs.clear();
                for &(provider, ref client, accumulator) in &providers {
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
