use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hash;
use rustc_errors::ErrorGuaranteed;
use rustc_macros::{Decodable, Encodable};
use rustc_middle::mir::measurement::{instance_id, region_id};
use rustc_middle::ty::TyCtxt;

#[derive(Clone, Default, Hash, Encodable, Decodable)]
pub struct CapturePlan {
    pub optimized: BTreeSet<(u128, u128)>,
}

impl CapturePlan {
    pub fn from_cgu<'tcx>(
        tcx: TyCtxt<'tcx>, cgu: &rustc_middle::mono::CodegenUnit<'tcx>,
    ) -> Result<Self, ErrorGuaranteed> {
        let mut plan = Self::default();
        for &item in cgu.items().keys() {
            let rustc_middle::mono::MonoItem::Fn(instance) = item else { continue };
            for declaration in tcx.measurement_declarations(instance)? {
                let key = declaration.key;
                if key.owner(tcx) != rustc_span::def_id::LOCAL_CRATE {
                    continue;
                }
                let instance = instance_id(tcx, key.target);
                let region = region_id(tcx, key.target, declaration.region);
                plan.optimized.insert((u128::from_le_bytes(instance.to_le_bytes()), u128::from_le_bytes(region.to_le_bytes())));
            }
        }
        Ok(plan)
    }
}

#[derive(Clone, Default, Encodable, Decodable)]
pub struct SourcePlans {
    pub all: CapturePlan,
    pub by_module: BTreeMap<Vec<u8>, CapturePlan>,
}

impl SourcePlans {
    pub fn collect(tcx: TyCtxt<'_>) -> Result<Self, ErrorGuaranteed> {
        let mut plans = Self::default();
        for cgu in tcx.collect_and_partition_mono_items(()).codegen_units {
            let plan = CapturePlan::from_cgu(tcx, cgu)?;
            plans.all.optimized.extend(&plan.optimized);
            plans.by_module.insert(cgu.name().as_str().as_bytes().to_vec(), plan);
        }
        Ok(plans)
    }

    pub fn import_key(&self, inputs: &BTreeSet<Vec<u8>>) -> u128 {
        use rustc_data_structures::fingerprint::Fingerprint;
        use rustc_data_structures::stable_hash::StableHasher;
        let mut hasher = StableHasher::new();
        for input in inputs {
            if let Some(plan) = self.by_module.get(input) {
                input.hash(&mut hasher);
                plan.hash(&mut hasher);
            }
        }
        let value: Fingerprint = hasher.finish();
        u128::from_le_bytes(value.to_le_bytes())
    }
}

pub use rustc_middle::middle::measurement::{FunctionCosts, InstructionCosts, IrObservations, Observed, Snapshot};

#[derive(Clone, Encodable, Decodable)]
pub struct PlacedProvider {
    pub provider: String,
    pub accumulator: String,
    pub host: rustc_metadata::MeasurementHost,
}

#[derive(Clone, Encodable, Decodable)]
pub struct MeasurementPlacement {
    pub providers: Vec<PlacedProvider>,
    pub cross_thread: bool,
    pub backtrace: bool,
    pub tls_model: rustc_target::spec::TlsModel,
}

impl MeasurementPlacement {
    pub fn module_key(&self, reached: &BTreeSet<(usize, u64)>) -> u128 {
        use rustc_data_structures::fingerprint::Fingerprint;
        use rustc_data_structures::stable_hash::StableHasher;
        let mut hasher = StableHasher::new();
        for provider in &self.providers {
            provider.provider.hash(&mut hasher);
            provider.accumulator.hash(&mut hasher);
            provider.host.svh.hash(&mut hasher);
        }
        reached.hash(&mut hasher);
        let value: Fingerprint = hasher.finish();
        u128::from_le_bytes(value.to_le_bytes())
    }

    pub fn collect(tcx: TyCtxt<'_>) -> Result<Self, ErrorGuaranteed> {
        use rustc_session::config::{CrateType, Lto, ProcMacroExecutionStrategy};
        let sess = tcx.sess;
        let mut providers = Vec::new();
        if tcx.crate_types().iter().any(|ty| !matches!(ty, CrateType::Rlib | CrateType::ProcMacro))
        {
            let crates = std::iter::once(rustc_span::def_id::LOCAL_CRATE)
                .chain(tcx.crates(()).iter().copied());
            let accumulators: Vec<_> = crates
                .flat_map(|cnum| tcx.measurement_accumulators(cnum).iter().copied())
                .collect();
            let mut failure = None;
            if !accumulators.is_empty() && !matches!(sess.lto(), Lto::Thin | Lto::Fat) {
                failure = Some(tcx.dcx().err(format!(
                    "this artifact links the measurement accumulator of `{}`; adds are placed in cross-crate LTO, so build it with `-C lto=thin` or `-C lto=fat`",
                    tcx.def_path_str(accumulators[0]),
                )));
            } else {
                for provider in accumulators {
                    match placed_provider(tcx, provider) {
                        Ok(placed) => providers.push(placed),
                        Err(message) => failure = Some(tcx.dcx().err(message)),
                    }
                }
            }
            if let Some(guar) = failure {
                return Err(guar);
            }
        }
        Ok(Self {
            providers,
            cross_thread: sess.opts.unstable_opts.proc_macro_execution_strategy
                == ProcMacroExecutionStrategy::CrossThread,
            backtrace: sess.opts.unstable_opts.proc_macro_backtrace,
            tls_model: sess.tls_model(),
        })
    }
}

fn placed_provider(
    tcx: TyCtxt<'_>,
    provider: rustc_span::def_id::DefId,
) -> Result<PlacedProvider, String> {
    use rustc_middle::middle::measurement::MeasurementStaticKind;
    let name = tcx.def_path_str(provider);
    let host = rustc_metadata::creader::CStore::from_tcx(tcx)
        .measurement_provider_host(tcx, provider)
        .ok_or_else(|| format!(
            "this artifact links the measurement accumulator of `{name}` but has no host build of its provider; pass `-Z unstable-options --extern measurement,noprelude:{}=<host dylib>`",
            tcx.crate_name(provider.krate),
        ))?;
    host.client().map_err(|error| format!("loading measurement provider `{name}`: {error}"))?;
    Ok(PlacedProvider {
        provider: name,
        accumulator: rustc_middle::mir::measurement_static_symbol(tcx, provider, MeasurementStaticKind::Accumulator),
        host,
    })
}


const OBSERVATION_HEADER: &[u8] = b"rustc-ir-observations\0\x05";
const DIGEST_BYTES: usize = 32;

pub fn write_observations(
    path: &std::path::Path, observations: &IrObservations,
) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    use rustc_serialize::opaque::FileEncoder;
    use rustc_serialize::{Encodable, Encoder};
    use rustc_span::{SourceFileHash, SourceFileHashAlgorithm};
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    {
        let mut encoder = FileEncoder::new(temp.path())?;
        encoder.emit_raw_bytes(OBSERVATION_HEADER);
        encoder.emit_raw_bytes(&[0; DIGEST_BYTES]);
        observations.encode(&mut encoder);
        encoder.finish().map_err(|(_, error)| error)?;
    }
    let file = temp.as_file_mut();
    file.seek(SeekFrom::Start((OBSERVATION_HEADER.len() + DIGEST_BYTES) as u64))?;
    let digest = SourceFileHash::new(SourceFileHashAlgorithm::Sha256, &mut *file)?;
    file.seek(SeekFrom::Start(OBSERVATION_HEADER.len() as u64))?;
    file.write_all(digest.hash_bytes())?;
    file.flush()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

pub fn read_observations(path: &std::path::Path) -> std::io::Result<IrObservations> {
    use std::io::{Error, ErrorKind};
    use rustc_serialize::opaque::MemDecoder;
    use rustc_serialize::Decodable;
    use rustc_span::{SourceFileHash, SourceFileHashAlgorithm};
    let data = std::fs::read(path)?;
    let body = data.strip_prefix(OBSERVATION_HEADER)
        .ok_or_else(|| Error::new(ErrorKind::InvalidData, "unrecognized IR observation version"))?;
    let (expected, payload) = body.split_at_checked(DIGEST_BYTES)
        .ok_or_else(|| Error::new(ErrorKind::UnexpectedEof, "missing IR observation digest"))?;
    if SourceFileHash::new_in_memory(SourceFileHashAlgorithm::Sha256, payload).hash_bytes() != expected {
        return Err(Error::new(ErrorKind::InvalidData, "IR observation digest mismatch"));
    }
    let mut decoder = MemDecoder::new(payload, 0)
        .map_err(|()| Error::new(ErrorKind::InvalidData, "incomplete IR observation file"))?;
    let result = IrObservations::decode(&mut decoder);
    if decoder.remaining() != 0 {
        return Err(Error::new(ErrorKind::InvalidData, "unexpected trailing IR observation data"));
    }
    Ok(result)
}
