use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::slice;

use rustc_codegen_ssa::ModuleCodegen;
use rustc_codegen_ssa::back::write::CodegenContext;
use rustc_codegen_ssa::block_cost::BlockCostRun;
use rustc_codegen_ssa::measurement::{
    ExternalCall, ExternalKind, InstructionCosts, MeasurementReport, MeasurementSolution,
    ModuleIdentity, ModuleMeasurementData, NamedFunction, PlacedSite, ReachedFunction,
    SolveRequest,
};

use crate::ModuleLlvm;
use crate::context::to_llvm_tls_model;
use crate::llvm::{self, ToLlvmBool};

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

    fn reached_guid(&self, provider: usize, function: &llvm::Value) -> Option<u64> {
        let mut guid = 0;
        unsafe { llvm::LLVMRustMeasurementReachedGuid(&*self.0, provider, function, &mut guid) }
            .then_some(guid)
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

/// What placing the adds of one post-LTO module leaves for the join.
#[derive(Default)]
pub(crate) struct Placed {
    pub named: Vec<NamedFunction>,
    pub data: ModuleMeasurementData,
    /// The thin-link bitcode of the module's summary, taken after pricing and before placement.
    pub summary: Vec<u8>,
}

pub(crate) fn place(
    cgcx: &CodegenContext,
    llmod: &llvm::Module,
    reach: &MeasurementReach,
) -> Result<Placed, String> {
    let placement = &*cgcx.measurement_placement;
    if placement.providers.is_empty() {
        return Ok(Placed::default());
    }
    unsafe { llvm::LLVMRustMeasurementAssignGuids(llmod) };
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
    set_min_iteration_regions(llmod, placement, providers.iter().map(|&(_, _, accumulator)| accumulator));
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
    let mut class_ids = Vec::new();
    let mut class_accumulators = Vec::new();
    let mut class_costs = Vec::new();
    let mut reached = Vec::with_capacity(providers.len());
    let mut named = Vec::new();
    let mut next = unsafe { llvm::LLVMGetFirstFunction(llmod) };
    while let Some(function) = next {
        reached.clear();
        reached.extend(
            providers.iter().enumerate().filter(|&(index, _)| reach.reaches(index, function)),
        );
        if !reached.is_empty() && unsafe { llvm::LLVMCountBasicBlocks(function) } != 0 {
            let priced = super::measurement::function_costs(0, function)?;
            let classes = super::measurement::cost_classes(function)?;
            let symbol = String::from_utf8_lossy(&priced.symbol);
            named.extend(reached.iter().filter_map(|&(index, _)| {
                reach.reached_guid(index, function).map(|guid| NamedFunction {
                    function: ReachedFunction { provider: index, guid },
                    name: symbol.to_string(),
                })
            }));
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
                let class_of = &classes[index];
                let class_count = class_of.iter().max().map_or(1, |&last| last + 1);
                if class_count > 1 {
                    class_ids.clear();
                    class_accumulators.clear();
                    class_costs.clear();
                    for class in 0..class_count {
                        let subset: Vec<InstructionCosts> = instructions
                            .iter()
                            .zip(class_of)
                            .filter(|&(_, &of)| of == class)
                            .map(|(instruction, _)| instruction.clone())
                            .collect();
                        for &(_, &(provider, ref client, accumulator)) in &reached {
                            let cost = run.cost(client, provider, &subset).map_err(|error| {
                                format!(
                                    "pricing cost class {class} of block {index} of {symbol}: {error}"
                                )
                            })?;
                            class_ids.push(class as u32 + 1);
                            class_accumulators.push(accumulator);
                            class_costs.push(cost);
                        }
                    }
                    unsafe {
                        llvm::LLVMRustSetClassCosts(
                            current,
                            class_ids.as_ptr(),
                            class_accumulators.as_ptr(),
                            class_costs.as_ptr(),
                            class_ids.len(),
                        )
                    };
                }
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
    let mut data = module_functions(llmod);
    let summary = module_summary(llmod)?;
    let accumulator_symbols: Vec<&str> =
        placement.providers.iter().map(|provider| provider.accumulator.as_str()).collect();
    data.sites = place_adds(llmod, &accumulator_symbols)?;
    Ok(Placed { named, data, summary })
}

/// `!llvm.measurement.min_iteration`: the loop regions the summary solves least iterations for.
fn set_min_iteration_regions<'a>(
    llmod: &llvm::Module,
    placement: &rustc_codegen_ssa::measurement::MeasurementPlacement,
    accumulators: impl Iterator<Item = &'a llvm::Value>,
) {
    let mut named = Vec::new();
    let mut words = Vec::new();
    for (provider, accumulator) in placement.providers.iter().zip(accumulators) {
        for min in &provider.min_iterations {
            for &(_, region) in &min.regions {
                named.push(accumulator);
                words.extend([region as u64, (region >> 64) as u64]);
            }
        }
    }
    if !named.is_empty() {
        unsafe {
            llvm::LLVMRustSetMeasurementMinIteration(
                llmod,
                named.as_ptr(),
                words.as_ptr(),
                named.len(),
            )
        };
    }
}

fn display_name(symbol: &str) -> String {
    rustc_demangle::try_demangle(symbol)
        .map_or_else(|_| symbol.to_owned(), |demangled| format!("{demangled:#}"))
}

fn module_functions(llmod: &llvm::Module) -> ModuleMeasurementData {
    unsafe extern "C" fn record(
        raw: *mut c_void,
        guid: u64,
        name: *const u8,
        name_len: libc::size_t,
        exported: bool,
        roots: *const u8,
        roots_len: libc::size_t,
    ) {
        let data = unsafe { &mut *raw.cast::<ModuleMeasurementData>() };
        let symbol = String::from_utf8_lossy(unsafe { slice::from_raw_parts(name, name_len) });
        data.names.entry(guid).or_insert_with(|| display_name(&symbol));
        if exported {
            data.exported.push(guid);
        }
        if roots_len != 0 {
            let accumulators =
                String::from_utf8_lossy(unsafe { slice::from_raw_parts(roots, roots_len) });
            data.roots.insert(guid, accumulators.split(',').map(str::to_owned).collect());
        }
    }
    let mut data = ModuleMeasurementData::default();
    unsafe {
        llvm::LLVMRustVisitMeasurementFunctions(llmod, std::ptr::from_mut(&mut data).cast(), record)
    };
    data
}

fn module_summary(llmod: &llvm::Module) -> Result<Vec<u8>, String> {
    let mut status = None;
    let bytes = llvm::build_byte_buffer(|buffer| {
        status = Some(unsafe { llvm::LLVMRustMeasurementModuleSummary(llmod, buffer) });
    });
    let status = status.expect("the buffer builder runs its closure");
    status.into_result().map_err(|()| {
        format!(
            "summarizing the priced graphs of the module: {}",
            llvm::last_error().unwrap_or_else(|| "LLVM returned failure without a message".into()),
        )
    })?;
    Ok(bytes)
}

/// Runs the placement pass and returns the adds it remarks.
fn place_adds(llmod: &llvm::Module, accumulators: &[&str]) -> Result<Vec<PlacedSite>, String> {
    struct Capture<'a> {
        accumulators: &'a [&'a str],
        sites: Vec<PlacedSite>,
        error: Option<String>,
    }

    fn text(pointer: *const u8, length: libc::size_t) -> String {
        if length == 0 {
            return String::new();
        }
        String::from_utf8_lossy(unsafe { slice::from_raw_parts(pointer, length) }).into_owned()
    }

    unsafe extern "C" fn record(
        raw: *mut c_void,
        has_location: bool,
        file: *const u8,
        file_len: libc::size_t,
        line: libc::c_uint,
        count: libc::size_t,
        keys: *const *const u8,
        key_lens: *const libc::size_t,
        values: *const *const u8,
        value_lens: *const libc::size_t,
    ) {
        let capture = unsafe { &mut *raw.cast::<Capture<'_>>() };
        let args: Vec<(String, String)> = (0..count)
            .map(|index| unsafe {
                (
                    text(*keys.add(index), *key_lens.add(index)),
                    text(*values.add(index), *value_lens.add(index)),
                )
            })
            .collect();
        let args: Vec<(&str, &str)> =
            args.iter().map(|(key, value)| (key.as_str(), value.as_str())).collect();
        let file = has_location.then(|| text(file, file_len));
        match PlacedSite::from_remark(capture.accumulators, file, line, &args) {
            Ok(site) => capture.sites.push(site),
            Err(error) => {
                capture.error.get_or_insert(format!("reading a PlacedAdd remark: {error}"));
            }
        }
    }

    let mut capture = Capture { accumulators, sites: Vec::new(), error: None };
    let status = unsafe {
        llvm::LLVMRustPlaceMeasurements(llmod, (&raw mut capture).cast(), record)
    };
    status.into_result().map_err(|()| {
        format!(
            "placing measurements: {}",
            llvm::last_error().unwrap_or_else(|| "LLVM returned failure without a message".into()),
        )
    })?;
    match capture.error {
        Some(error) => Err(error),
        None => Ok(capture.sites),
    }
}

struct Solution(&'static mut llvm::MeasurementSolution);

impl Drop for Solution {
    fn drop(&mut self) {
        unsafe { llvm::LLVMRustFreeMeasurementSolution(&mut *(self.0 as *mut _)) }
    }
}

/// Solves the priced summaries of every post-LTO module.
pub(crate) fn solve(request: &SolveRequest<'_>) -> Result<MeasurementSolution, String> {
    let buffers = request
        .modules
        .iter()
        .map(|&(name, path)| {
            std::fs::read(path).map(|bytes| (name, bytes)).map_err(|error| {
                format!("reading the measurement summary of `{name}` from {}: {error}", path.display())
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let names: Vec<*const u8> = buffers.iter().map(|(name, _)| name.as_ptr()).collect();
    let name_lens: Vec<usize> = buffers.iter().map(|(name, _)| name.len()).collect();
    let data: Vec<*const u8> = buffers.iter().map(|(_, bytes)| bytes.as_ptr()).collect();
    let data_lens: Vec<usize> = buffers.iter().map(|(_, bytes)| bytes.len()).collect();
    let accumulators: Vec<*const u8> =
        request.regions.iter().map(|region| region.accumulator.as_ptr()).collect();
    let accumulator_lens: Vec<usize> =
        request.regions.iter().map(|region| region.accumulator.len()).collect();
    let regions: Vec<u64> = request
        .regions
        .iter()
        .flat_map(|region| [region.region.1 as u64, (region.region.1 >> 64) as u64])
        .collect();
    let solution = unsafe {
        llvm::LLVMRustSolveMeasurement(
            names.as_ptr(),
            name_lens.as_ptr(),
            data.as_ptr(),
            data_lens.as_ptr(),
            buffers.len(),
            accumulators.as_ptr(),
            accumulator_lens.as_ptr(),
            regions.as_ptr(),
            request.regions.len(),
            request.exported.as_ptr(),
            request.exported.len(),
        )
    }
    .map(Solution)
    .ok_or_else(|| {
        format!(
            "solving the measurement graphs: {}",
            llvm::last_error().unwrap_or_else(|| "LLVM returned failure without a message".into()),
        )
    })?;
    let min_iteration = (0..request.regions.len())
        .map(|region| {
            let mut value = 0;
            unsafe { llvm::LLVMRustMeasurementSolutionMinIteration(&*solution.0, region, &mut value) }
                .then_some(value)
        })
        .collect();
    unsafe extern "C" fn external(
        raw: *mut c_void,
        region: usize,
        callee: bool,
        function: u64,
        target: u64,
    ) {
        let calls = unsafe { &mut *raw.cast::<Vec<ExternalCall>>() };
        let kind = if callee { ExternalKind::Callee } else { ExternalKind::EmptyIndirect };
        calls.push(ExternalCall { region, kind, function, target });
    }
    unsafe extern "C" fn reached(raw: *mut c_void, function: u64, root: u64) {
        unsafe { &mut *raw.cast::<Vec<(u64, u64)>>() }.push((function, root));
    }
    let mut calls = Vec::new();
    unsafe {
        llvm::LLVMRustMeasurementSolutionVisitExternal(
            &*solution.0,
            std::ptr::from_mut(&mut calls).cast(),
            external,
        )
    };
    let mut reach = Vec::new();
    unsafe {
        llvm::LLVMRustMeasurementSolutionVisitReach(
            &*solution.0,
            std::ptr::from_mut(&mut reach).cast(),
            reached,
        )
    };
    Ok(MeasurementSolution { min_iteration, external: calls, reach })
}

/// A fat-LTO module's identity: the hash of its bitcode before adds are placed.
pub(crate) fn identity(module: &ModuleCodegen<ModuleLlvm>) -> ModuleIdentity {
    use rustc_codegen_ssa::traits::ModuleBufferMethods;
    use rustc_data_structures::fingerprint::Fingerprint;
    use rustc_data_structures::stable_hash::StableHasher;
    use std::hash::Hash;

    let buffer = crate::back::lto::ModuleBuffer::new(module.module_llvm.llmod(), false);
    let mut hasher = StableHasher::new();
    buffer.data().hash(&mut hasher);
    let value: Fingerprint = hasher.finish();
    ModuleIdentity {
        reached: Vec::new(),
        module: module.name.clone(),
        key: format!("{:032x}", u128::from_le_bytes(value.to_le_bytes())),
    }
}

/// Defines each provider's `ir_hash` (`u128`) and `triple` (`&'static str`) data symbols.
pub(crate) fn define_report(
    llcx: &llvm::Context,
    llmod: &llvm::Module,
    report: &MeasurementReport,
) {
    let length = llvm::LLVMIntTypeInContext(llcx, report.pointer_bits);
    let hash_type = llvm::LLVMIntTypeInContext(llcx, u128::BITS);
    let u64_type = llvm::LLVMIntTypeInContext(llcx, u64::BITS);
    let triple = unsafe {
        llvm::LLVMConstStringInContext2(
            llcx,
            report.triple.as_ptr().cast(),
            report.triple.len(),
            true.to_llvm_bool(),
        )
    };
    let bytes = define_global(
        llmod,
        "__rust_measurement_triple_bytes",
        unsafe { llvm::LLVMTypeOf(triple) },
        triple,
    );
    unsafe { llvm::LLVMSetLinkage(bytes, llvm::Linkage::PrivateLinkage) };
    let fields = [bytes, unsafe {
        llvm::LLVMConstInt(length, report.triple.len() as u64, false.to_llvm_bool())
    }];
    let str_ref =
        unsafe { llvm::LLVMConstStructInContext(llcx, fields.as_ptr(), 2, false.to_llvm_bool()) };
    for provider in &report.providers {
        let words = [provider.ir_hash as u64, (provider.ir_hash >> 64) as u64];
        let hash = unsafe { llvm::LLVMConstIntOfArbitraryPrecision(hash_type, 2, words.as_ptr()) };
        define_global(llmod, &provider.ir_hash_symbol, hash_type, hash);
        define_global(
            llmod,
            &provider.triple_symbol,
            unsafe { llvm::LLVMTypeOf(str_ref) },
            str_ref,
        );
        for min in &provider.min_iteration {
            let value = unsafe { llvm::LLVMConstInt(u64_type, min.value, false.to_llvm_bool()) };
            define_global(llmod, &min.symbol, u64_type, value);
        }
    }
}

fn define_global<'ll>(
    llmod: &'ll llvm::Module,
    name: &str,
    ty: &'ll llvm::Type,
    initializer: &'ll llvm::Value,
) -> &'ll llvm::Value {
    let name = std::ffi::CString::new(name).expect("symbol names have no NUL");
    let global = unsafe { llvm::LLVMAddGlobal(llmod, ty, name.as_ptr()) };
    unsafe { llvm::LLVMSetInitializer(global, initializer) };
    llvm::LLVMSetGlobalConstant(global, true.to_llvm_bool());
    global
}
