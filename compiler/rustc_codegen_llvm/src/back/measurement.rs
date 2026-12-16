use std::collections::BTreeSet;
use std::ffi::c_void;
use std::num::NonZeroU64;

use crate::llvm;

use rustc_codegen_ssa::measurement::{FunctionCosts, FunctionSubtarget, InstructionCosts, IrObservations, Observed, Snapshot};

pub(crate) struct Observer<'a> {
    pub(crate) plan: &'a rustc_codegen_ssa::measurement::CapturePlan,
    pub(crate) artifacts: IrObservations,
    error: Option<String>,
}

impl<'a> Observer<'a> {
    pub(crate) fn new(plan: &'a rustc_codegen_ssa::measurement::CapturePlan) -> Self {
        Self {
            plan,
            artifacts: IrObservations {
                requested_optimized: plan.optimized.clone(),
                requested_before_isel: plan.before_isel.clone(),
                ..IrObservations::default()
            },
            error: None,
        }
    }

    pub(crate) fn optimized(&mut self, target: &llvm::TargetMachine, module: &llvm::Module) {
        if !self.plan.optimized.is_empty() {
            self.artifacts.optimized = Observed::Complete(None);
            unsafe { observe(std::ptr::from_mut(self).cast(), target, module, None) };
        }
    }

    pub(crate) fn complete_selector(&mut self) {
        if !self.plan.before_isel.is_empty() && matches!(self.artifacts.before_isel, Observed::NotReached) {
            self.artifacts.before_isel = Observed::Complete(Vec::new());
        }
    }

    pub(crate) fn finish(self) -> Result<IrObservations, String> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.artifacts),
        }
    }
}

pub(crate) unsafe extern "C" fn observe(
    context: *mut c_void,
    target: &llvm::TargetMachine,
    module: &llvm::Module,
    active: Option<&llvm::Value>,
) {
    struct OriginSelection<'a> {
        keys: &'a BTreeSet<(u128, u128)>,
        found: BTreeSet<(u128, u128)>,
    }
    unsafe extern "C" fn matches(
        context: *mut c_void, il: u64, ih: u64, rl: u64, rh: u64,
    ) -> bool {
        let selection = unsafe { &mut *context.cast::<OriginSelection<'_>>() };
        let instance = (u128::from(ih) << 64) | u128::from(il);
        let region = (u128::from(rh) << 64) | u128::from(rl);
        let key = (instance, region);
        if selection.keys.contains(&key) {
            selection.found.insert(key);
            true
        } else {
            false
        }
    }
    let observer = unsafe { &mut *context.cast::<Observer<'_>>() };
    if observer.error.is_some() {
        return;
    }
    let keys = if active.is_some() { &observer.plan.before_isel } else { &observer.plan.optimized };
    let mut selection = OriginSelection { keys, found: BTreeSet::new() };
    let mut found = false;
    let status = unsafe {
        llvm::LLVMRustHasMeasurementOrigin(module, active, std::ptr::from_mut(&mut selection).cast(), matches, &mut found)
    };
    if status.into_result().is_err() {
        observer.error = Some(format!("reading instruction measurement origins: {}",
            llvm::last_error().unwrap_or_else(|| "LLVM returned failure without a message".into())));
        return;
    }
    if !found {
        return;
    }
    match capture(target, module, active, selection.found) {
        Ok(snapshot) if active.is_some() => {
            match &mut observer.artifacts.before_isel {
                Observed::NotReached => observer.artifacts.before_isel = Observed::Complete(vec![snapshot]),
                Observed::Complete(snapshots) => snapshots.push(snapshot),
            }
        }
        Ok(snapshot) => observer.artifacts.optimized = Observed::Complete(Some(snapshot)),
        Err(error) => observer.error = Some(error),
    }
}

pub(crate) fn capture(
    target: &llvm::TargetMachine,
    module: &llvm::Module,
    active_function: Option<&llvm::Value>,
    origins: BTreeSet<(u128, u128)>,
) -> Result<Snapshot, String> {
    let bitcode = llvm::build_byte_buffer(|buffer| unsafe {
        llvm::LLVMRustModuleBitcode(module, buffer);
    });
    let mut functions = Vec::new();
    let mut module_index = 0;
    let mut next = unsafe { llvm::LLVMGetFirstFunction(module) };
    while let Some(function) = next {
        if active_function.is_none_or(|active| std::ptr::eq(active, function))
            && unsafe { llvm::LLVMCountBasicBlocks(function) } != 0
        {
            let costs = function_costs(target, module_index, function)?;
            if tracing::enabled!(target: "rustc_codegen_llvm::measurement_live_tti", tracing::Level::INFO) {
                verify_live_costs(target, module, function, active_function.is_some(), &costs)?;
            }
            functions.push(costs);
            if active_function.is_some() {
                break;
            }
        }
        next = unsafe { llvm::LLVMGetNextFunction(function) };
        module_index += 1;
    }
    if active_function.is_some() && functions.is_empty() {
        return Err("capture instruction costs: selected LLVM function is absent from the module or has no body".into());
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
    before_isel: bool, captured: &FunctionCosts,
) -> Result<(), String> {
    let unit_bytes = module_identifier(module);
    let unit = String::from_utf8_lossy(unit_bytes);
    let unit_hex = hex_bytes(unit_bytes).to_string();
    let symbol_hex = hex_bytes(&captured.symbol).to_string();
    let name = String::from_utf8_lossy(&captured.symbol);
    let stage = if before_isel { "before-instruction-selection" } else { "optimized" };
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
                        "checking {stage} TTI for {unit}/{name} instruction {b}/{i} {kind:?}: observed {:?}/{}, live {actual:?}/{scale}",
                        expected.numerators[slot], expected.denominator,
                    ));
                }
                tracing::info!(target: "rustc_codegen_llvm::measurement_live_tti", %stage,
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
    tracing::info!(target: "rustc_codegen_llvm::measurement_live_tti", %stage, %unit_hex, %symbol_hex, function = %name,
        module_index = captured.module_index, queries = total, "verified live instruction costs");
    Ok(())
}
