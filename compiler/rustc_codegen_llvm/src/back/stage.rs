//! The G2 measurement stage: one measured instance and every local item it uses, codegened into
//! its own module, through the thin-LTO pipeline with the upstream bitcode, then frozen as
//! pre-optimized. Value providers measure this module; the final LTO takes it as it is.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use rustc_codegen_ssa::back::lto::SerializedModule;
use rustc_codegen_ssa::back::write::{
    CodegenContext, ModuleConfig, SharedEmitter, ThinLtoInput, codegen_context,
};
use rustc_codegen_ssa::measurement::MeasurementPlacement;
use rustc_codegen_ssa::traits::WriteBackendMethods;
use rustc_codegen_ssa::{CompiledModule, ModuleCodegen, ModuleKind};
use rustc_data_structures::fingerprint::Fingerprint;
use rustc_data_structures::stable_hash::StableHasher;
use rustc_errors::{DiagCtxt, ErrorGuaranteed, FatalError, catch_fatal_errors};
use rustc_hir::attrs::Linkage;
use rustc_middle::middle::measurement::MeasurementStage;
use rustc_middle::mir::OUTERMOST_SOURCE_SCOPE;
use rustc_middle::mir::measurement::{instance_id, region_id};
use rustc_middle::mono::{CodegenUnit, CodegenUnitNameBuilder, MonoItem, MonoItemData, Visibility};
use rustc_middle::ty::{Instance, TyCtxt};
use rustc_session::config::{Lto, OutputType};

use super::lto::{self, ModuleBuffer};
use crate::{LlvmCodegenBackend, ModuleLlvm, base, llvm};

/// An object whose only content is the stage's bitcode in the bitcode section, for an rlib
/// member: the final LTO loads it as a pre-optimized module.
pub(crate) fn measurement_stage_object<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    stage: &MeasurementStage,
) -> CompiledModule {
    let name = CodegenUnitNameBuilder::measurement_stage_name(tcx, instance).to_string();
    let module = ModuleLlvm::new(tcx, &name);
    let no_builtins = tcx.sess.target.no_builtins || rustc_hir::find_attr!(tcx, crate, NoBuiltins);
    let config = Arc::new(ModuleConfig::new(ModuleKind::Regular, tcx, no_builtins));
    let cgcx = codegen_context(tcx, config, MeasurementPlacement::unplaced(tcx.sess), None);
    super::write::embed_bitcode(&cgcx, module.llcx, module.llmod(), &stage.snapshot.bitcode);
    let outputs = tcx.output_filenames(());
    let object = outputs.temp_path_for_cgu(OutputType::Object, &name);
    super::write::write_output_file(
        tcx.dcx(),
        module.tm.raw(),
        no_builtins,
        module.llmod(),
        &object,
        None,
        llvm::FileType::ObjectFile,
        &tcx.prof,
        tcx.sess.verify_llvm_ir(),
    );
    ModuleCodegen::new_regular(name, module)
        .into_compiled_module(true, false, false, false, false, outputs)
}

pub(crate) fn measurement_stage<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
) -> Result<MeasurementStage, ErrorGuaranteed> {
    let _timer = tcx.prof.generic_activity_with_arg("measurement_stage", instance.to_string());
    let id = |fingerprint: Fingerprint| u128::from_le_bytes(fingerprint.to_le_bytes());
    let declared: BTreeSet<(u128, u128)> = tcx
        .measurement_declarations(instance)?
        .iter()
        .filter(|declaration| declaration.root == OUTERMOST_SOURCE_SCOPE)
        .map(|declaration| {
            (id(instance_id(tcx, instance)), id(region_id(tcx, instance, declaration.region)))
        })
        .collect();

    let cgu = tcx.arena.alloc(stage_unit(tcx, instance));
    let mut module = base::codegen_unit_module(tcx, cgu);
    let name = module.name.clone();

    let config = Arc::new(ModuleConfig::new(
        ModuleKind::Regular,
        tcx,
        rustc_hir::find_attr!(tcx, crate, NoBuiltins),
    ));
    let cgcx = CodegenContext {
        lto: Lto::Thin,
        use_linker_plugin_lto: false,
        incr_comp_session_dir: None,
        ..codegen_context(tcx, Arc::clone(&config), MeasurementPlacement::unplaced(tcx.sess), None)
    };
    let tm_factory = LlvmCodegenBackend(()).target_machine_factory(
        tcx.sess,
        cgcx.opt_level,
        &cgcx.backend_features,
    );
    let symbol = tcx.symbol_name(instance).name.to_owned();
    let rlibs = upstream_bitcode(tcx);

    let (shared_emitter, emitter_main) = SharedEmitter::new();
    let frozen = catch_fatal_errors(|| {
        let prof = &tcx.prof;
        let dcx = DiagCtxt::new(Box::new(shared_emitter.clone()));
        let dcx = dcx.handle();
        super::write::optimize(&cgcx, prof, &shared_emitter, &mut module, &config);
        let buffer = ModuleBuffer::new(module.module_llvm.llmod(), true);
        let input = ThinLtoInput::Red { name: name.clone(), buffer: SerializedModule::Local(buffer) };
        let (thin_modules, _) = lto::run_thin(&cgcx, prof, dcx, &[symbol], &rlibs, vec![input]);
        let stage = thin_modules
            .iter()
            .find(|thin_module| thin_module.name() == name)
            .expect("thin LTO dropped the measurement stage module");
        let frozen = lto::optimize_thin_module(&cgcx, prof, dcx, tm_factory, stage);
        let llmod = frozen.module_llvm.llmod();
        unsafe { llvm::LLVMRustModuleSetPreOptimized(llmod) };
        super::measurement::matching_origins(llmod, &declared)
            .and_then(|origins| super::measurement::capture(llmod, origins))
    });
    drop(shared_emitter);
    emitter_main.check(tcx.sess, true);
    let snapshot = frozen
        .unwrap_or_else(|FatalError| FatalError.raise())
        .map_err(|error| tcx.dcx().err(format!("measurement stage of `{instance}`: {error}")))?;

    let mut hasher = StableHasher::new();
    std::hash::Hasher::write(&mut hasher, &snapshot.bitcode);
    let ir_hash: Fingerprint = hasher.finish();
    Ok(MeasurementStage { snapshot, ir_hash: id(ir_hash) })
}

/// The stage's unit: `instance` external, every other function it uses an internal copy.
/// Statics are only declared; the crate's own units define them.
fn stage_unit<'tcx>(tcx: TyCtxt<'tcx>, instance: Instance<'tcx>) -> CodegenUnit<'tcx> {
    let name = CodegenUnitNameBuilder::measurement_stage_name(tcx, instance);
    let mut cgu = CodegenUnit::new_measurement_stage(name);
    for &item in tcx.measurement_stage_items(instance) {
        let MonoItem::Fn(item_instance) = item else { continue };
        let linkage = if item_instance == instance { Linkage::External } else { Linkage::Internal };
        cgu.items_mut().insert(
            item,
            MonoItemData {
                inlined: false,
                linkage,
                visibility: Visibility::Default,
                size_estimate: item.size_estimate(tcx),
            },
        );
    }
    cgu.compute_size_estimate();
    cgu
}

/// The rlibs whose embedded bitcode the final LTO would read: every upstream crate linked as an
/// rlib, minus the crates that never take part in LTO.
fn upstream_bitcode(tcx: TyCtxt<'_>) -> Vec<PathBuf> {
    let ignored = |cnum| {
        !tcx.sess.target.no_builtins && (tcx.is_compiler_builtins(cnum) || tcx.is_no_builtins(cnum))
    };
    tcx.crates(())
        .iter()
        .filter(|&&cnum| !ignored(cnum))
        .filter_map(|&cnum| tcx.used_crate_source(cnum).rlib.clone())
        .collect()
}
