use std::collections::BTreeSet;
use std::ffi::c_void;
use std::num::NonZeroU64;

use crate::llvm;

use rustc_codegen_ssa::measurement::{FunctionCosts, InstructionCosts, IrObservations, Observed, Snapshot};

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
            functions.push(function_costs(target, module_index, function)?);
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
    Ok(Snapshot { origins, bitcode, functions })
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
    Ok(FunctionCosts { module_index, symbol, blocks: capture.blocks })
}
