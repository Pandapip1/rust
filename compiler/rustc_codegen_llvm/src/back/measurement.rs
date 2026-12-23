use std::collections::BTreeSet;
use std::ffi::c_void;
use std::num::NonZeroU64;

use crate::llvm;

use rustc_codegen_ssa::measurement::{FunctionCosts, FunctionSubtarget, InstructionCosts, IrObservations, Observed, Snapshot};

pub(crate) struct Observer<'a> {
    plan: &'a rustc_codegen_ssa::measurement::CapturePlan,
    artifacts: IrObservations,
}

impl<'a> Observer<'a> {
    pub(crate) fn new(plan: &'a rustc_codegen_ssa::measurement::CapturePlan) -> Self {
        Self {
            plan,
            artifacts: IrObservations {
                requested_optimized: plan.optimized.clone(),
                ..IrObservations::default()
            },
        }
    }

    pub(crate) fn optimized(&mut self, target: &llvm::TargetMachine, module: &llvm::Module) -> Result<(), String> {
        if self.plan.optimized.is_empty() {
            return Ok(());
        }
        self.artifacts.optimized = Observed::Complete(None);
        let origins = matching_origins(module, &self.plan.optimized)?;
        if !origins.is_empty() {
            self.artifacts.optimized = Observed::Complete(Some(capture(target, module, origins)?));
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> IrObservations {
        self.artifacts
    }
}

fn matching_origins(
    module: &llvm::Module,
    keys: &BTreeSet<(u128, u128)>,
) -> Result<BTreeSet<(u128, u128)>, String> {
    struct OriginSelection<'a> {
        keys: &'a BTreeSet<(u128, u128)>,
        found: BTreeSet<(u128, u128)>,
    }
    unsafe extern "C" fn record(
        context: *mut c_void, il: u64, ih: u64, rl: u64, rh: u64,
    ) {
        let selection = unsafe { &mut *context.cast::<OriginSelection<'_>>() };
        let instance = (u128::from(ih) << 64) | u128::from(il);
        let region = (u128::from(rh) << 64) | u128::from(rl);
        let key = (instance, region);
        if selection.keys.contains(&key) {
            selection.found.insert(key);
        }
    }
    let mut selection = OriginSelection { keys, found: BTreeSet::new() };
    let status = unsafe {
        llvm::LLVMRustVisitMeasurementOrigins(module, std::ptr::from_mut(&mut selection).cast(), record)
    };
    if status.into_result().is_err() {
        return Err(format!("reading instruction measurement origins: {}",
            llvm::last_error().unwrap_or_else(|| "LLVM returned failure without a message".into())));
    }
    Ok(selection.found)
}

fn capture(
    target: &llvm::TargetMachine,
    module: &llvm::Module,
    origins: BTreeSet<(u128, u128)>,
) -> Result<Snapshot, String> {
    let bitcode = llvm::build_byte_buffer(|buffer| unsafe {
        llvm::LLVMRustModuleBitcode(module, buffer);
    });
    let mut functions = Vec::new();
    let mut module_index = 0;
    let mut next = unsafe { llvm::LLVMGetFirstFunction(module) };
    while let Some(function) = next {
        if unsafe { llvm::LLVMCountBasicBlocks(function) } != 0 {
            let costs = function_costs(target, module_index, function)?;
            if tracing::enabled!(target: "rustc_codegen_llvm::measurement_live_tti", tracing::Level::INFO) {
                verify_live_costs(target, module, function, &costs)?;
            }
            functions.push(costs);
        }
        next = unsafe { llvm::LLVMGetNextFunction(function) };
        module_index += 1;
    }
    Ok(Snapshot { module_identifier: module_identifier(module).to_vec(), origins, bitcode, functions })
}

fn function_costs(
    target: &llvm::TargetMachine,
    module_index: usize,
    function: &llvm::Value,
) -> Result<FunctionCosts, String> {
    struct Capture {
        blocks: Vec<Vec<InstructionCosts>>,
        error: Option<String>,
    }

    unsafe extern "C" fn record(
        context: *mut c_void,
        block: usize,
        costs: &[llvm::InstructionCost; 4],
        scale: i64,
    ) {
        let capture = unsafe { &mut *context.cast::<Capture>() };
        let Some(denominator) = u64::try_from(scale).ok().and_then(NonZeroU64::new) else {
            capture.error = Some(format!("LLVM returned invalid cost denominator {scale}"));
            return;
        };
        let numerators = costs.each_ref().map(|cost| cost.available.then_some(cost.numerator));
        if let Some(instructions) = capture.blocks.get_mut(block) {
            instructions.push(InstructionCosts { numerators, denominator });
        } else {
            capture.error = Some(format!("LLVM returned missing block index {block}"));
        }
    }

    let symbol = llvm::get_value_name(function);
    let count = unsafe { llvm::LLVMCountBasicBlocks(function) } as usize;
    let mut capture = Capture {
        blocks: (0..count).map(|_| Vec::new()).collect(),
        error: None,
    };
    unsafe {
        llvm::LLVMRustVisitInstructionCosts(target, function, (&raw mut capture).cast(), record);
    }
    if let Some(cause) = capture.error {
        return Err(format!(
            "capture instruction costs for {}: {cause}",
            String::from_utf8_lossy(&symbol),
        ));
    }
    let mut subtarget: Option<FunctionSubtarget> = None;
    unsafe extern "C" fn record_subtarget(context: *mut c_void, fields: &[llvm::TargetBytes; 5]) {
        let [triple, cpu, tune_cpu, features, feature_bits] = fields.each_ref().map(|field| {
            if field.size == 0 {
                Vec::new()
            } else {
                unsafe { std::slice::from_raw_parts(field.data, field.size) }.to_vec()
            }
        });
        unsafe {
            *context.cast::<Option<FunctionSubtarget>>() =
                Some(FunctionSubtarget { triple, cpu, tune_cpu, features, feature_bits });
        }
    }
    unsafe {
        llvm::LLVMRustVisitFunctionSubtarget(target, function, (&raw mut subtarget).cast(), record_subtarget);
    }
    Ok(FunctionCosts { module_index, symbol, subtarget, blocks: capture.blocks })
}

fn module_identifier(module: &llvm::Module) -> &[u8] {
    let mut len = 0;
    let data = unsafe { llvm::LLVMGetModuleIdentifier(module, &mut len) };
    if len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(data, len) } }
}

fn hex_bytes(bytes: &[u8]) -> impl std::fmt::Display + '_ {
    std::fmt::from_fn(move |f| {
        for byte in bytes { write!(f, "{byte:02x}")?; }
        Ok(())
    })
}

fn verify_live_costs(
    target: &llvm::TargetMachine, module: &llvm::Module, function: &llvm::Value,
    captured: &FunctionCosts,
) -> Result<(), String> {
    let unit_bytes = module_identifier(module);
    let unit = String::from_utf8_lossy(unit_bytes);
    let unit_hex = hex_bytes(unit_bytes).to_string();
    let symbol_hex = hex_bytes(&captured.symbol).to_string();
    let name = String::from_utf8_lossy(&captured.symbol);
    let kinds = [
        llvm::LiveCostKind::ReciprocalThroughput, llvm::LiveCostKind::Latency,
        llvm::LiveCostKind::CodeSize, llvm::LiveCostKind::SizeAndLatency,
    ];
    let mut next_block = Some(unsafe { llvm::LLVMGetFirstBasicBlock(function) });
    let mut total = 0usize;
    for (b, expected_block) in captured.blocks.iter().enumerate() {
        let block = next_block.ok_or_else(|| format!("checking live TTI for {unit}/{name}: missing block {b}"))?;
        let mut next_instruction = unsafe { llvm::LLVMGetFirstInstruction(block) };
        for (i, expected) in expected_block.iter().enumerate() {
            let instruction = next_instruction.ok_or_else(|| format!("checking live TTI for {unit}/{name}: missing instruction {b}/{i}"))?;
            for (slot, kind) in kinds.into_iter().enumerate() {
                let mut cost = llvm::InstructionCost { numerator: 0, available: false };
                let mut scale = 0;
                unsafe { llvm::LLVMRustLiveInstructionCost(target, instruction, kind, &mut cost, &mut scale) };
                let actual = cost.available.then_some(cost.numerator);
                if actual != expected.numerators[slot] || u64::try_from(scale) != Ok(expected.denominator.get()) {
                    return Err(format!(
                        "checking optimized TTI for {unit}/{name} instruction {b}/{i} {kind:?}: observed {:?}/{}, live {actual:?}/{scale}",
                        expected.numerators[slot], expected.denominator,
                    ));
                }
                tracing::info!(target: "rustc_codegen_llvm::measurement_live_tti",
                    %unit_hex, %symbol_hex, module_index = captured.module_index, block = b, instruction = i,
                    ?kind, available = cost.available, numerator = ?actual, denominator = scale, "live TTI case");
                total += 1;
            }
            next_instruction = unsafe { llvm::LLVMGetNextInstruction(instruction) };
        }
        if next_instruction.is_some() {
            return Err(format!("checking live TTI for {unit}/{name}: unrecorded instruction in block {b}"));
        }
        next_block = unsafe { llvm::LLVMGetNextBasicBlock(block) };
    }
    if next_block.is_some() {
        return Err(format!("checking live TTI for {unit}/{name}: unrecorded block"));
    }
    tracing::info!(target: "rustc_codegen_llvm::measurement_live_tti", %unit_hex, %symbol_hex, function = %name,
        module_index = captured.module_index, queries = total, "verified live instruction costs");
    Ok(())
}
