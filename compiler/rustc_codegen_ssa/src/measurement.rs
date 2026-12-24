use std::collections::BTreeSet;
use std::hash::Hash;
use rustc_errors::ErrorGuaranteed;
use rustc_macros::{Decodable, Encodable};
use rustc_middle::ty::TyCtxt;

pub use rustc_middle::middle::measurement::{FunctionCosts, InstructionCosts, Snapshot};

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
        accumulator: rustc_middle::mir::measurement_static_symbol(tcx, provider, MeasurementStaticKind::Accumulator),
        host,
    })
}

