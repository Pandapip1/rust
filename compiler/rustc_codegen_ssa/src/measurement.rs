use rustc_errors::ErrorGuaranteed;
use rustc_macros::{Decodable, Encodable};
use rustc_middle::ty::TyCtxt;
use std::collections::BTreeSet;
use std::hash::Hash;

pub use rustc_middle::middle::measurement::{FunctionCosts, InstructionCosts, Snapshot};

#[derive(Clone, Encodable, Decodable)]
pub struct PlacedProvider {
    pub provider: String,
    pub accumulator: String,
    pub ir_hash: String,
    pub triple: String,
    pub host: rustc_metadata::MeasurementHost,
}

#[derive(Clone, Encodable, Decodable)]
pub struct MeasurementPlacement {
    pub providers: Vec<PlacedProvider>,
    pub cross_thread: bool,
    pub backtrace: bool,
    pub tls_model: rustc_target::spec::TlsModel,
    pub triple: String,
    pub pointer_bits: u32,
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
        use rustc_session::config::{CrateType, Lto};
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
        Ok(Self { providers, ..Self::unplaced(sess) })
    }

    /// No provider places adds: a G2 stage module stays without them (P3).
    pub fn unplaced(sess: &rustc_session::Session) -> Self {
        use rustc_session::config::ProcMacroExecutionStrategy;
        Self {
            providers: Vec::new(),
            cross_thread: sess.opts.unstable_opts.proc_macro_execution_strategy
                == ProcMacroExecutionStrategy::CrossThread,
            backtrace: sess.opts.unstable_opts.proc_macro_backtrace,
            tls_model: sess.tls_model(),
            triple: sess.opts.target_triple.tuple().to_owned(),
            pointer_bits: u32::from(sess.target.pointer_width),
        }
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
        accumulator: rustc_middle::mir::measurement_static_symbol(
            tcx,
            provider,
            MeasurementStaticKind::Accumulator,
        ),
        ir_hash: rustc_middle::mir::measurement_static_symbol(
            tcx,
            provider,
            MeasurementStaticKind::IrHash,
        ),
        triple: rustc_middle::mir::measurement_static_symbol(
            tcx,
            provider,
            MeasurementStaticKind::Triple,
        ),
        host,
    })
}

/// What one post-LTO module contributes to the hash of the priced program: its name and the
/// key that determines its post-LTO contents (the ThinLTO cache key with the placement key, or
/// the hash of its bitcode after fat LTO).
#[derive(Clone, Debug, Encodable, Decodable)]
pub struct ModuleIdentity {
    pub module: String,
    pub key: String,
}

#[derive(Clone, Encodable, Decodable)]
pub struct ReportedProvider {
    pub provider: String,
    pub ir_hash: u128,
    pub ir_hash_symbol: String,
    pub triple_symbol: String,
}

/// The final artifact's measurement report: defined as data symbols after its LTO and written
/// as `<artifact>.work.json`.
#[derive(Clone, Encodable, Decodable)]
pub struct MeasurementReport {
    pub triple: String,
    pub pointer_bits: u32,
    pub providers: Vec<ReportedProvider>,
}

impl MeasurementReport {
    pub fn new(placement: &MeasurementPlacement, mut identities: Vec<ModuleIdentity>) -> Self {
        identities.sort_by(|a, b| a.module.cmp(&b.module));
        let mut providers: Vec<_> = placement
            .providers
            .iter()
            .map(|provider| ReportedProvider {
                provider: provider.provider.clone(),
                ir_hash: ir_hash(&provider.provider, &identities),
                ir_hash_symbol: provider.ir_hash.clone(),
                triple_symbol: provider.triple.clone(),
            })
            .collect();
        providers.sort_by(|a, b| a.provider.cmp(&b.provider));
        Self { triple: placement.triple.clone(), pointer_bits: placement.pointer_bits, providers }
    }

    pub fn json(&self) -> String {
        let providers: Vec<_> = self
            .providers
            .iter()
            .map(|provider| {
                serde_json::json!({
                    "provider": provider.provider,
                    "triple": self.triple,
                    "ir_hash": format!("{:032x}", provider.ir_hash),
                })
            })
            .collect();
        serde_json::to_string_pretty(&providers).expect("a report is valid JSON")
    }
}

fn ir_hash(provider: &str, identities: &[ModuleIdentity]) -> u128 {
    use rustc_data_structures::fingerprint::Fingerprint;
    use rustc_data_structures::stable_hash::StableHasher;
    let mut hasher = StableHasher::new();
    provider.hash(&mut hasher);
    for identity in identities {
        identity.module.hash(&mut hasher);
        identity.key.hash(&mut hasher);
    }
    let value: Fingerprint = hasher.finish();
    u128::from_le_bytes(value.to_le_bytes())
}
