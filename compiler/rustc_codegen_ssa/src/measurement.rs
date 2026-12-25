use rustc_errors::ErrorGuaranteed;
use rustc_macros::{Decodable, Encodable};
use rustc_middle::ty::TyCtxt;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hash;
use std::path::{Path, PathBuf};

pub use rustc_middle::middle::measurement::{FunctionCosts, InstructionCosts, Snapshot};

/// A `#[measurement_min_iteration(P, name = ..)]` static: the symbol the artifact defines and the
/// loop markers of that name on an event path, as the (instance, region) ids their instructions
/// carry.
#[derive(Clone, Debug, Encodable, Decodable)]
pub struct MinIteration {
    pub name: String,
    pub symbol: String,
    pub regions: Vec<(u128, u128)>,
}

/// The name of one loop marker on an event path.
#[derive(Clone, Debug, Encodable, Decodable)]
pub struct LoopName {
    pub instance: u128,
    pub region: u128,
    pub name: String,
}

#[derive(Clone, Encodable, Decodable)]
pub struct PlacedProvider {
    pub provider: String,
    pub accumulator: String,
    pub ir_hash: String,
    pub triple: String,
    pub min_iterations: Vec<MinIteration>,
    pub loops: Vec<LoopName>,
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
            for min in &provider.min_iterations {
                min.name.hash(&mut hasher);
                min.regions.hash(&mut hasher);
            }
        }
        reached.hash(&mut hasher);
        let value: Fingerprint = hasher.finish();
        u128::from_le_bytes(value.to_le_bytes())
    }

    /// Every loop region a `#[measurement_min_iteration]` names, once per provider and region.
    pub fn solve_regions(&self) -> Vec<SolveRegion> {
        self.providers
            .iter()
            .enumerate()
            .flat_map(|(provider, placed)| {
                placed.min_iterations.iter().flat_map(move |min| {
                    min.regions.iter().map(move |&region| SolveRegion {
                        provider,
                        name: min.name.clone(),
                        accumulator: placed.accumulator.clone(),
                        region,
                    })
                })
            })
            .collect()
    }

    pub fn collect(tcx: TyCtxt<'_>) -> Result<Self, ErrorGuaranteed> {
        use rustc_session::config::{CrateType, Lto};
        let sess = tcx.sess;
        let mut providers = Vec::new();
        if tcx.crate_types().iter().any(|ty| !matches!(ty, CrateType::Rlib | CrateType::ProcMacro))
        {
            let crates = || {
                std::iter::once(rustc_span::def_id::LOCAL_CRATE)
                    .chain(tcx.crates(()).iter().copied())
            };
            let accumulators: Vec<_> = crates()
                .flat_map(|cnum| tcx.measurement_accumulators(cnum).iter().copied())
                .collect();
            let min_iterations: Vec<_> = crates()
                .flat_map(|cnum| tcx.measurement_min_iterations(cnum).iter().copied())
                .collect();
            let mut failure = None;
            if !accumulators.is_empty() && !matches!(sess.lto(), Lto::Thin | Lto::Fat) {
                failure = Some(tcx.dcx().err(format!(
                    "this artifact links the measurement accumulator of `{}`; adds are placed in cross-crate LTO, so build it with `-C lto=thin` or `-C lto=fat`",
                    tcx.def_path_str(accumulators[0]),
                )));
            } else {
                for provider in accumulators {
                    match placed_provider(tcx, provider, &min_iterations) {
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
    min_iterations: &[(rustc_span::def_id::DefId, rustc_span::Symbol)],
) -> Result<PlacedProvider, String> {
    use rustc_middle::middle::measurement::MeasurementStaticKind;
    let name = tcx.def_path_str(provider);
    let loop_regions = tcx.measurement_loop_regions(());
    let loops = loop_regions
        .iter()
        .filter(|region| region.provider == provider)
        .map(|region| LoopName {
            instance: region.instance,
            region: region.region,
            name: region.name.to_string(),
        })
        .collect();
    let min_iterations = min_iterations
        .iter()
        .filter(|&&(owner, _)| owner == provider)
        .map(|&(_, loop_name)| {
            let regions: Vec<(u128, u128)> = loop_regions
                .iter()
                .filter(|region| region.provider == provider && region.name == loop_name)
                .map(|region| (region.instance, region.region))
                .collect();
            if regions.is_empty() {
                return Err(format!(
                    "`#[measurement_min_iteration({name}, name = {loop_name})]` names no marker on an event path: no loop marked `#[measure({name}, name = {loop_name})]` is reachable from a root of `{name}`"
                ));
            }
            Ok(MinIteration {
                name: loop_name.to_string(),
                symbol: rustc_middle::mir::measurement_static_symbol(
                    tcx,
                    provider,
                    MeasurementStaticKind::MinIteration(loop_name),
                ),
                regions,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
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
        min_iterations,
        loops,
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
    /// The functions the summary index says roots reach in this module, by provider index.
    pub reached: Vec<ReachedFunction>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Encodable, Decodable)]
pub struct ReachedFunction {
    pub provider: usize,
    pub guid: u64,
}

/// A reached function a worker saw while placing adds: the only source of names.
#[derive(Clone, Debug, Encodable, Decodable)]
pub struct NamedFunction {
    pub function: ReachedFunction,
    pub name: String,
}

#[derive(Clone, Encodable, Decodable)]
pub struct PartitionFunction {
    pub guid: u64,
    pub name: Option<String>,
}

#[derive(Clone, Encodable, Decodable)]
pub struct PartitionModule {
    pub module: String,
    pub functions: Vec<PartitionFunction>,
}

#[derive(Clone, Encodable, Decodable)]
pub struct ReportedSite {
    pub roots: Vec<String>,
    pub regions: Vec<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub kind: SiteKind,
    pub k: String,
}

/// A call whose cost entered the least iteration of a region and is not priced by the program:
/// a callee outside it, or an indirect call no function can answer.
#[derive(Clone, Encodable, Decodable)]
pub struct ReportedExternal {
    pub region: String,
    pub function: String,
    pub kind: ExternalKind,
    pub callee: String,
}

#[derive(Clone, Encodable, Decodable)]
pub struct ReportedMinIteration {
    pub name: String,
    pub symbol: String,
    pub value: u64,
}

#[derive(Clone, Encodable, Decodable)]
pub struct ReportedProvider {
    pub provider: String,
    pub ir_hash: u128,
    pub ir_hash_symbol: String,
    pub triple_symbol: String,
    pub partition: Vec<PartitionModule>,
    pub sites: Vec<ReportedSite>,
    pub min_iteration: Vec<ReportedMinIteration>,
    pub external: Vec<ReportedExternal>,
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
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        placement: &MeasurementPlacement,
        mut identities: Vec<ModuleIdentity>,
        named: &[(&str, &[NamedFunction])],
        data: &[ModuleMeasurementData],
        regions: &[SolveRegion],
        solution: &MeasurementSolution,
    ) -> Result<Self, String> {
        identities.sort_by(|a, b| a.module.cmp(&b.module));
        let names = Names::new(data);
        let mut providers = placement
            .providers
            .iter()
            .enumerate()
            .map(|(index, provider)| {
                let partition = partition(index, &identities, named);
                Ok(ReportedProvider {
                    provider: provider.provider.clone(),
                    ir_hash: ir_hash(&provider.provider, &identities, &partition),
                    ir_hash_symbol: provider.ir_hash.clone(),
                    triple_symbol: provider.triple.clone(),
                    partition,
                    sites: sites(index, provider, data, &names, solution)?,
                    min_iteration: min_iterations(index, provider, regions, solution)?,
                    external: external(index, regions, &names, solution),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        providers.sort_by(|a, b| a.provider.cmp(&b.provider));
        Ok(Self {
            triple: placement.triple.clone(),
            pointer_bits: placement.pointer_bits,
            providers,
        })
    }

    pub fn json(&self) -> String {
        let providers: Vec<_> = self
            .providers
            .iter()
            .map(|provider| {
                let partition: Vec<_> = provider
                    .partition
                    .iter()
                    .map(|module| {
                        let functions: Vec<_> = module
                            .functions
                            .iter()
                            .map(|function| {
                                let mut entry = serde_json::json!({
                                    "guid": format!("{:016x}", function.guid),
                                });
                                if let Some(name) = &function.name {
                                    entry["name"] = serde_json::Value::from(name.as_str());
                                }
                                entry
                            })
                            .collect();
                        serde_json::json!({ "module": module.module, "functions": functions })
                    })
                    .collect();
                let sites: Vec<_> = provider
                    .sites
                    .iter()
                    .map(|site| {
                        serde_json::json!({
                            "root": site.roots,
                            "region": site.regions,
                            "file": site.file,
                            "line": site.line,
                            "kind": site.kind.as_str(),
                            "k": site.k,
                        })
                    })
                    .collect();
                let min_iteration: serde_json::Map<String, serde_json::Value> = provider
                    .min_iteration
                    .iter()
                    .map(|min| (min.name.clone(), serde_json::Value::from(min.value)))
                    .collect();
                let external: Vec<_> = provider
                    .external
                    .iter()
                    .map(|call| {
                        serde_json::json!({
                            "region": call.region,
                            "kind": call.kind.as_str(),
                            "function": call.function,
                            "callee": call.callee,
                        })
                    })
                    .collect();
                serde_json::json!({
                    "provider": provider.provider,
                    "triple": self.triple,
                    "ir_hash": format!("{:032x}", provider.ir_hash),
                    "partition": partition,
                    "sites": sites,
                    "min_iteration": min_iteration,
                    "min_iteration_external": external,
                })
            })
            .collect();
        serde_json::to_string_pretty(&providers).expect("a report is valid JSON")
    }
}

/// The modules with the functions a provider's roots reach in each: GUIDs from the summary index
/// and from the workers that placed adds, names only from those workers.
fn partition(
    provider: usize,
    identities: &[ModuleIdentity],
    named: &[(&str, &[NamedFunction])],
) -> Vec<PartitionModule> {
    use std::collections::BTreeMap;
    let mut modules: BTreeMap<&str, BTreeMap<u64, Option<String>>> = BTreeMap::new();
    for identity in identities {
        let functions = modules.entry(&identity.module).or_default();
        for reached in identity.reached.iter().filter(|reached| reached.provider == provider) {
            functions.entry(reached.guid).or_insert(None);
        }
    }
    for &(module, functions) in named {
        let entry = modules.entry(module).or_default();
        for function in functions.iter().filter(|function| function.function.provider == provider) {
            entry.insert(function.function.guid, Some(function.name.clone()));
        }
    }
    modules
        .into_iter()
        .filter(|(_, functions)| !functions.is_empty())
        .map(|(module, functions)| PartitionModule {
            module: module.to_owned(),
            functions: functions
                .into_iter()
                .map(|(guid, name)| PartitionFunction { guid, name })
                .collect(),
        })
        .collect()
}

fn ir_hash(provider: &str, identities: &[ModuleIdentity], partition: &[PartitionModule]) -> u128 {
    use rustc_data_structures::fingerprint::Fingerprint;
    use rustc_data_structures::stable_hash::StableHasher;
    let mut hasher = StableHasher::new();
    provider.hash(&mut hasher);
    for identity in identities {
        identity.module.hash(&mut hasher);
        identity.key.hash(&mut hasher);
    }
    for module in partition {
        module.module.hash(&mut hasher);
        for function in &module.functions {
            function.guid.hash(&mut hasher);
        }
    }
    let value: Fingerprint = hasher.finish();
    u128::from_le_bytes(value.to_le_bytes())
}

/// How the compiler computes the cost one placed add contributes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encodable, Decodable)]
pub enum SiteKind {
    Block,
    Loop,
    Libc,
}

impl SiteKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Loop => "loop",
            Self::Libc => "libc",
        }
    }

    fn parse(text: &str) -> Result<Self, String> {
        [Self::Block, Self::Loop, Self::Libc]
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .ok_or_else(|| format!("unknown add kind `{text}`"))
    }
}

/// One add the placement pass put in a function, as its PlacedAdd remark describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedSite {
    pub provider: usize,
    pub function: u64,
    pub file: Option<String>,
    pub line: u32,
    pub kind: SiteKind,
    pub k: String,
    /// The (instance, region) ids the add covers, in the order the remark lists them.
    pub origins: Vec<(u128, u128)>,
}

impl PlacedSite {
    /// Reads the arguments of a PlacedAdd remark: `GUID`, `Accumulator` (a provider's accumulator
    /// symbol), `Kind`, `K` and any number of `Origin`s (`<instance>/<region>/<context>`).
    pub fn from_remark(
        accumulators: &[&str],
        file: Option<String>,
        line: u32,
        args: &[(&str, &str)],
    ) -> Result<Self, String> {
        let (mut guid, mut provider, mut kind, mut k) = (None, None, None, None);
        let mut origins = Vec::new();
        for &(key, value) in args {
            match key {
                "GUID" => {
                    guid = Some(
                        value.parse::<u64>().map_err(|error| format!("GUID `{value}`: {error}"))?,
                    )
                }
                "Accumulator" => {
                    provider = Some(
                        accumulators
                            .iter()
                            .position(|&accumulator| accumulator == value)
                            .ok_or_else(|| format!("`{value}` is no provider's accumulator"))?,
                    )
                }
                "Kind" => kind = Some(SiteKind::parse(value)?),
                "K" => k = Some(value.to_owned()),
                "Origin" => {
                    let origin = parse_origin(value)?;
                    if !origins.contains(&origin) {
                        origins.push(origin);
                    }
                }
                other => return Err(format!("unknown argument `{other}`")),
            }
        }
        let missing = |what: &str| format!("no `{what}` argument");
        Ok(Self {
            provider: provider.ok_or_else(|| missing("Accumulator"))?,
            function: guid.ok_or_else(|| missing("GUID"))?,
            file,
            line,
            kind: kind.ok_or_else(|| missing("Kind"))?,
            k: k.ok_or_else(|| missing("K"))?,
            origins,
        })
    }
}

fn parse_origin(value: &str) -> Result<(u128, u128), String> {
    let mut parts = value.splitn(3, '/');
    let (Some(instance), Some(region), Some(_context)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(format!("origin `{value}` is not <instance>/<region>/<context>"));
    };
    let id = |text: &str| {
        text.parse::<u128>().map_err(|error| format!("origin `{value}`: id `{text}`: {error}"))
    };
    Ok((id(instance)?, id(region)?))
}

/// What a worker records of one post-LTO module besides its object: the function names, roots and
/// exports its summary talks about in GUIDs, and the adds it placed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleMeasurementData {
    /// Display names of every function the module defines or declares, by GUID.
    pub names: BTreeMap<u64, String>,
    /// For each root function the module defines, the accumulator symbols it is a root of.
    pub roots: BTreeMap<u64, Vec<String>>,
    /// The GUIDs of the functions the module defines with non-local linkage.
    pub exported: Vec<u64>,
    pub sites: Vec<PlacedSite>,
}

impl ModuleMeasurementData {
    pub fn to_json(&self) -> String {
        let sites: Vec<_> = self
            .sites
            .iter()
            .map(|site| {
                serde_json::json!({
                    "provider": site.provider,
                    "function": site.function,
                    "file": site.file,
                    "line": site.line,
                    "kind": site.kind.as_str(),
                    "k": site.k,
                    "origins": site
                        .origins
                        .iter()
                        .map(|(instance, region)| format!("{instance}/{region}"))
                        .collect::<Vec<_>>(),
                })
            })
            .collect();
        serde_json::to_string(&serde_json::json!({
            "names": self.names.iter().map(|(guid, name)| serde_json::json!([guid, name])).collect::<Vec<_>>(),
            "roots": self.roots.iter().map(|(guid, accumulators)| serde_json::json!([guid, accumulators])).collect::<Vec<_>>(),
            "exported": self.exported,
            "sites": sites,
        }))
        .expect("module measurement data is valid JSON")
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        use serde_json::Value;
        let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
        let list = |value: &Value, key: &str| -> Result<Vec<Value>, String> {
            value
                .get(key)
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(|| format!("no `{key}` list"))
        };
        let number = |value: &Value| {
            value.as_u64().ok_or_else(|| format!("expected an unsigned number, found {value}"))
        };
        let string = |value: &Value| {
            value.as_str().map(str::to_owned).ok_or_else(|| format!("expected a string, found {value}"))
        };
        let names = list(&value, "names")?
            .iter()
            .map(|entry| Ok((number(&entry[0])?, string(&entry[1])?)))
            .collect::<Result<_, String>>()?;
        let roots = list(&value, "roots")?
            .iter()
            .map(|entry| {
                let accumulators = entry[1]
                    .as_array()
                    .ok_or_else(|| format!("expected a list of accumulators, found {}", entry[1]))?
                    .iter()
                    .map(string)
                    .collect::<Result<_, String>>()?;
                Ok((number(&entry[0])?, accumulators))
            })
            .collect::<Result<_, String>>()?;
        let exported = list(&value, "exported")?.iter().map(number).collect::<Result<_, _>>()?;
        let sites = list(&value, "sites")?
            .iter()
            .map(|site| {
                let origins = site["origins"]
                    .as_array()
                    .ok_or_else(|| format!("no origins in {site}"))?
                    .iter()
                    .map(|origin| {
                        let text = string(origin)?;
                        let (instance, region) = text
                            .split_once('/')
                            .ok_or_else(|| format!("origin `{text}` is not <instance>/<region>"))?;
                        let id = |part: &str| {
                            part.parse::<u128>().map_err(|error| format!("origin `{text}`: {error}"))
                        };
                        Ok((id(instance)?, id(region)?))
                    })
                    .collect::<Result<_, String>>()?;
                Ok(PlacedSite {
                    provider: number(&site["provider"])? as usize,
                    function: number(&site["function"])?,
                    file: site["file"].as_str().map(str::to_owned),
                    line: number(&site["line"])? as u32,
                    kind: SiteKind::parse(&string(&site["kind"])?)?,
                    k: string(&site["k"])?,
                    origins,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Self { names, roots, exported, sites })
    }
}

/// The two files a post-LTO module's worker leaves for the join: the thin-link bitcode of its
/// priced summary, and its `ModuleMeasurementData`.
#[derive(Clone, Debug, Encodable, Decodable)]
pub struct ModuleMeasurementFiles {
    pub summary: PathBuf,
    pub data: PathBuf,
}

/// A loop region whose least iteration the solve computes.
#[derive(Clone, Debug)]
pub struct SolveRegion {
    pub provider: usize,
    pub name: String,
    pub accumulator: String,
    pub region: (u128, u128),
}

/// What the join hands the backend: every module's summary, the regions to solve and the
/// functions callable from outside the program.
pub struct SolveRequest<'a> {
    pub modules: Vec<(&'a str, &'a Path)>,
    pub regions: &'a [SolveRegion],
    pub exported: &'a [u64],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Encodable, Decodable)]
pub enum ExternalKind {
    /// A direct call to a function the program does not define: it costs its call only.
    Callee,
    /// An indirect call whose signature no address-taken function has: it costs its call only.
    EmptyIndirect,
}

impl ExternalKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Callee => "callee",
            Self::EmptyIndirect => "empty_indirect",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ExternalCall {
    /// The index in `SolveRequest::regions` of the region whose least iteration the call is on.
    pub region: usize,
    pub kind: ExternalKind,
    pub function: u64,
    /// The callee GUID, or the signature type id of the indirect call.
    pub target: u64,
}

/// The solve of the priced graphs of the whole program, after every backend.
#[derive(Clone, Debug, Default)]
pub struct MeasurementSolution {
    /// The least iteration cost of each requested region, or none when no physical copy of its
    /// loop is reached.
    pub min_iteration: Vec<Option<u64>>,
    pub external: Vec<ExternalCall>,
    /// (function GUID, root GUID) for every function a root reaches.
    pub reach: Vec<(u64, u64)>,
}

/// Function names by GUID over the whole program.
struct Names {
    by_guid: BTreeMap<u64, String>,
    roots: BTreeMap<u64, Vec<String>>,
}

impl Names {
    fn new(data: &[ModuleMeasurementData]) -> Self {
        let mut by_guid = BTreeMap::new();
        let mut roots = BTreeMap::new();
        for module in data {
            for (guid, name) in &module.names {
                by_guid.entry(*guid).or_insert_with(|| name.clone());
            }
            for (guid, accumulators) in &module.roots {
                roots.entry(*guid).or_insert_with(|| accumulators.clone());
            }
        }
        Self { by_guid, roots }
    }

    fn name(&self, guid: u64) -> String {
        self.by_guid.get(&guid).cloned().unwrap_or_else(|| format!("{guid:016x}"))
    }
}

fn sites(
    index: usize,
    provider: &PlacedProvider,
    data: &[ModuleMeasurementData],
    names: &Names,
    solution: &MeasurementSolution,
) -> Result<Vec<ReportedSite>, String> {
    let mut roots_of: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
    for &(function, root) in &solution.reach {
        let is_root_of_provider = names
            .roots
            .get(&root)
            .is_some_and(|accumulators| accumulators.contains(&provider.accumulator));
        if is_root_of_provider {
            roots_of.entry(function).or_default().insert(names.name(root));
        }
    }
    let loop_names: BTreeMap<(u128, u128), &str> = provider
        .loops
        .iter()
        .map(|region| ((region.instance, region.region), region.name.as_str()))
        .collect();
    data.iter()
        .flat_map(|module| &module.sites)
        .filter(|site| site.provider == index)
        .map(|site| {
            let roots: Vec<String> = roots_of
                .get(&site.function)
                .ok_or_else(|| {
                    format!(
                        "the add placed in `{}` for `{}` is reached by no root of that provider in the program after optimization",
                        names.name(site.function),
                        provider.provider,
                    )
                })?
                .iter()
                .cloned()
                .collect();
            let mut regions: Vec<String> = Vec::new();
            for origin in &site.origins {
                if let Some(name) = loop_names.get(origin)
                    && !regions.iter().any(|region| region == name)
                {
                    regions.push((*name).to_owned());
                }
            }
            if regions.is_empty() {
                regions = roots.clone();
            }
            Ok(ReportedSite {
                roots,
                regions,
                file: site.file.clone(),
                line: site.file.is_some().then_some(site.line),
                kind: site.kind,
                k: site.k.clone(),
            })
        })
        .collect()
}

fn min_iterations(
    index: usize,
    provider: &PlacedProvider,
    regions: &[SolveRegion],
    solution: &MeasurementSolution,
) -> Result<Vec<ReportedMinIteration>, String> {
    let mut reported: Vec<_> = provider
        .min_iterations
        .iter()
        .map(|min| {
            let value = regions
                .iter()
                .zip(&solution.min_iteration)
                .filter(|(region, _)| region.provider == index && region.name == min.name)
                .filter_map(|(_, value)| *value)
                .min()
                .ok_or_else(|| {
                    format!(
                        "no physical copy of the loop `{}` survives optimization, so `{}` has no least iteration cost for it",
                        min.name, provider.provider,
                    )
                })?;
            Ok(ReportedMinIteration { name: min.name.clone(), symbol: min.symbol.clone(), value })
        })
        .collect::<Result<Vec<_>, String>>()?;
    reported.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(reported)
}

fn external(
    index: usize,
    regions: &[SolveRegion],
    names: &Names,
    solution: &MeasurementSolution,
) -> Vec<ReportedExternal> {
    let calls: BTreeSet<_> = solution
        .external
        .iter()
        .filter(|call| regions[call.region].provider == index)
        .map(|call| {
            let callee = match call.kind {
                ExternalKind::Callee => names.name(call.target),
                ExternalKind::EmptyIndirect => format!("{:016x}", call.target),
            };
            (regions[call.region].name.clone(), call.kind, names.name(call.function), callee)
        })
        .collect();
    calls
        .into_iter()
        .map(|(region, kind, function, callee)| ReportedExternal { region, function, kind, callee })
        .collect()
}
